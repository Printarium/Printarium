//! Only offer single-document edits against diagnostics published for this
//! buffer. All changes are proposals. Never write to the file or apply edits.
use super::imports;
use super::workspace::{byte, range};
use crate::ast::Span;
use crate::diagnostic::DiagnosticKind as Issue;
use crate::syntax::lexer::{Tag, lex, marks};
use crate::{pm, syntax};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

mod spelling;

type Buffers = HashMap<PathBuf, String>;

fn span(source: &str, range: &Value) -> Option<Span> {
    let start = byte(source, &range["start"])?;
    let end = byte(source, &range["end"])?;
    (start <= end).then_some(Span { start, end })
}

fn diagnostic(source: &str, span: Span, message: &str, issue: Option<&Issue>) -> Value {
    json!({"range":range(source,span),"severity":1,"source":"prtm","message":message,"data":issue})
}

/// Strings cannot cross lines. Other lexical errors are local too, so a
/// broken token need not obscure the following lines. PM options are also
/// single-line constructs. Mask only the bad row, preserving byte offsets,
/// and stop if recovery would remove the surrounding declaration.
pub(super) fn additional(path: &Path, source: &str, first: &Value) -> Vec<Value> {
    let Some(mut site) = span(source, &first["range"]) else {
        return vec![];
    };
    let pm = path.extension().is_some_and(|ext| ext == "pm");
    let scan = if pm { marks } else { lex };
    let mut extra = vec![];
    // Bound both the number of diagnostics and total bytes re-parsed per edit.
    if source.len() > 512 * 1024 {
        return extra;
    }
    if let Err(error) = scan(source) {
        if site != error.span {
            return extra;
        }
        let mut start = 0;
        for line in source.split_inclusive('\n') {
            if start > site.start
                && let Err(e) = scan(line)
            {
                let span = Span {
                    start: start + e.span.start,
                    end: start + e.span.end,
                };
                extra.push(diagnostic(source, span, &e.message, e.kind.as_deref()));
                if extra.len() == 15 {
                    break;
                }
            }
            start += line.len();
        }
    } else if pm {
        let mut copy = source.to_owned();
        for _ in 0..(512 * 1024 / source.len().max(1)).min(15) {
            let start = source[..site.start].rfind('\n').map_or(0, |n| n + 1);
            let end = source[start..]
                .find('\n')
                .map_or(source.len(), |n| start + n);
            if !source[start..end].starts_with([' ', '\t']) {
                break;
            }
            copy.replace_range(start..end, &" ".repeat(end - start));
            let Err(next) = pm::parse(path, &copy) else {
                break;
            };
            if next.span.start <= end || next.span.start == source.len() {
                break;
            }
            site = next.span;
            extra.push(diagnostic(
                source,
                site,
                &next.message,
                next.kind.as_deref(),
            ));
        }
    }
    extra
}

fn units(source: &str, site: Span, issue: &Issue, pm: bool) -> Vec<String> {
    let options = match issue {
        Issue::Length => &["mm", "pt"][..],
        Issue::Angle => &["deg"][..],
        _ => return vec![],
    };
    let literal = &source[site.start..site.end];
    // Do not change a variable, an expression or an artwork string. Preserve
    // the existing sign, exponent and decimal spelling of a numeric literal.
    let Ok(tokens) = marks(literal) else {
        return vec![];
    };
    if tokens.len() != 2
        || tokens[0].tag != Tag::Number
        || literal != tokens[0].text
        || pm && literal.starts_with('-')
    {
        return vec![];
    }
    let number = literal.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    options
        .iter()
        .map(|unit| format!("{number}{unit}"))
        .collect()
}

// A closing bracket can be missing before another closer or at the last
// complete token before a comment. Check the whole parse before offering it.
fn close(path: &Path, source: &str, site: Span, issue: &Issue, pm: bool) -> Option<(Span, String)> {
    let valid = |edit: Span, insert: &str| {
        let mut copy = source.to_owned();
        copy.replace_range(edit.start..edit.end, insert);
        if pm {
            pm::parse(path, &copy).is_ok()
        } else {
            syntax::parse(&copy).is_ok()
        }
    };
    if matches!(issue, Issue::UnclosedString) {
        let end = source[site.start..]
            .find(['\r', '\n'])
            .map_or(source.len(), |n| n + site.start);
        let edit = Span { start: end, end };
        return valid(edit, "\"").then(|| (edit, "\"".into()));
    }
    if !matches!(issue, Issue::Delimiter) {
        return None;
    }
    let tokens = (if pm { marks(source) } else { lex(source) }).ok()?;
    let mut stack = Vec::new();
    let mut end = 0;
    for t in tokens.iter().take_while(|t| t.span.start < site.start) {
        match t.text {
            "(" => stack.push(")"),
            "[" => stack.push("]"),
            ")" | "]" if stack.pop()? != t.text => return None,
            _ => {}
        }
        end = t.span.end;
    }
    let &expected = stack.last()?;
    let edit = Span { start: end, end };
    if valid(edit, expected) {
        return Some((edit, expected.into()));
    }
    let found = &source[site.start..site.end];
    if matches!(found, ")" | "]") && valid(site, expected) {
        return Some((site, expected.into()));
    }
    if stack.len() > 1 && stack.len() <= usize::from(syntax::NESTING_LIMIT) {
        let all = stack.into_iter().rev().collect::<String>();
        if valid(edit, &all) {
            return Some((edit, all));
        }
    }
    None
}

pub(super) fn actions(
    path: &Path,
    root: Option<&Path>,
    buffers: &Buffers,
    source: &str,
    params: &Value,
    published: &[Value],
) -> Value {
    let Some(uri) = params["textDocument"]["uri"].as_str() else {
        return json!([]);
    };
    let context = &params["context"];
    let mut actions = vec![];
    let pm = path.extension().is_some_and(|e| e == "pm");
    if !pm
        && let Some(only) = context["only"].as_array()
        && only
            .iter()
            .any(|kind| kind == "source" || kind == "source.organizeImports")
        && let Some(edits) = imports::organize(source, published)
    {
        actions.push(
            json!({"kind":"source.organizeImports","title":"Organize PF imports",
          "edit":{"changes":{(uri):edits}}}),
        );
    }
    let Some(selection) = span(source, &params["range"]) else {
        return Value::Array(actions);
    };
    if let Some(only) = context["only"].as_array()
        && !only.iter().any(|kind| kind == "quickfix" || kind == "")
    {
        return Value::Array(actions);
    }
    let mut program = None;
    let mut index = None;
    for item in published {
        if let Some(selected) = context["diagnostics"].as_array()
            && !selected.is_empty()
            && !selected.iter().any(|d| {
                d["range"] == item["range"]
                    && d["message"] == item["message"]
                    && (d["source"].is_null() || d["source"] == "prtm")
            })
        {
            continue;
        }
        let Some(site) = span(source, &item["range"]) else {
            continue;
        };
        let issue = Issue::deserialize(&item["data"]).ok();
        if site.start > selection.end || selection.start > site.end {
            continue;
        }
        if !pm {
            if item["code"] == "unused-import" {
                if let Some(edit) = imports::remove(source, site) {
                    let name = &source[site.start..site.end];
                    actions.push(
                        json!({"kind":"quickfix","title":format!("Remove unused import {name}"),
                        "diagnostics":[item],"edit":{"changes":{(uri):[edit]}}}),
                    );
                }
                continue;
            }
            if let Some(root) = root
                && let Some(wanted) = issue.as_ref().and_then(imports::wanted)
            {
                let exports = index.get_or_insert_with(|| imports::Index::new(path, root, buffers));
                for (statement, edit) in exports.suggest(path, root, buffers, source, wanted) {
                    actions.push(
                        json!({"kind":"quickfix","title":format!("Add '{statement}'"),
                      "diagnostics":[item],"edit":{"changes":{(uri):[edit]}}}),
                    );
                }
            }
        }
        let Some(issue) = issue.as_ref() else {
            continue;
        };
        let mut add = |edit: Span, text: String| {
            let old = &source[edit.start..edit.end];
            let title = if old.is_empty() {
                format!("Insert '{text}'")
            } else {
                format!("Replace '{old}' with '{text}'")
            };
            actions.push(json!({
                "title":title, "kind":"quickfix", "diagnostics":[item],
                "edit":{"changes":{(uri):[{"range":range(source,edit),"newText":text}]}}
            }));
        };
        let options = units(source, site, issue, pm);
        if !options.is_empty() {
            for literal in options {
                add(site, literal);
            }
            continue;
        }
        if let Some((edit, text)) = close(path, source, site, issue, pm) {
            add(edit, text);
            continue;
        }
        if let Some((edit, text)) =
            spelling::suggest(path, root, buffers, source, site, issue, &mut program)
        {
            add(edit, text);
        }
    }
    Value::Array(actions)
}

#[test]
fn unit_fixes_survive_diagnostic_rewording() {
    let source = "x = 5";
    let item = diagnostic(
        source,
        Span { start: 4, end: 5 },
        "A different explanation",
        Some(&Issue::Length),
    );
    let uri = "file:///test.pf";
    let params =
        json!({"textDocument":{"uri":uri},"range":item["range"],"context":{"diagnostics":[item]}});
    let edits = actions(
        Path::new("test.pf"),
        None,
        &Buffers::new(),
        source,
        &params,
        &[item],
    );
    for (i, text) in ["5mm", "5pt"].into_iter().enumerate() {
        assert_eq!(edits[i]["edit"]["changes"][uri][0]["newText"], text);
    }
}
