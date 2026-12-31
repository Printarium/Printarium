//! PM uses the compiler's field table, token spans and PF input declarations.
use super::{
    selectors,
    workspace::{Workspace, range},
};
use crate::{
    ast::Span,
    check, diagnostic, loader, pm,
    pm::{MANIFEST, key, role, top},
    process,
    syntax::lexer::{Tag, marks},
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

type Buffers = HashMap<PathBuf, String>;

pub(super) fn validate(
    path: &Path,
    source: &str,
    buffers: &Buffers,
) -> Result<(), diagnostic::Diagnostic> {
    let name = Path::new(path.file_name().unwrap_or_default());
    let doc = pm::parse(name, source)?;
    let root = path.parent().unwrap_or(path);
    for entry in doc.entries {
        let program = loader::load_with(&root.join(&entry.file), Some(root), buffers)
            .and_then(|p| check::with_bindings(&p, &entry.inputs).map(|_| p))
            .map_err(|e| {
                diagnostic::format(
                    Path::new(""),
                    source,
                    entry.file_span,
                    &format!("{} · {e}", entry.key),
                )
            })?;
        entry.check_groups(&program, &doc.exports, Path::new(""), source)?;
    }
    Ok(())
}

fn hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "entry" => "entry NAME \"file.pf\" · optional indented input = value",
        "typst" => "typst \"file.typ\" · inputs and fonts",
        "profile" => "profile NAME \"file.icc\"",
        "export" => "export NAME from ENTRY.GROUP",
        "take" => "Select artwork, marks, categories or individual mark names",
        "part" => "Select a part by instance key",
        "map" => "Encode one mark as a layer, spot, process or colorant",
        "layer" => "Name the technical layer in the exported PDF.",
        "spot" => {
            "Set the technical spot separation name. Process colors and All or None are reserved."
        }
        "process" => "Set the ISO 19593-1 processing step for this mark.",
        "colorant" => "Select a plate colorant for a PlateMaking process.",
        "files" => "group or item",
        "format" => "pdf, x4 PROFILE, mask-pdf or glb",
        "margin" | "bleed" => "Nonnegative length",
        _ => return None,
    })
}

// Preserve names that need quoting when suggesting a PF instance, mark or
// implicit output group. PM allows hyphens but not whitespace in a bare key.
fn spelling(name: &str) -> String {
    if name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        name.to_owned()
    } else {
        json!(name).to_string()
    }
}

pub(super) fn answer(
    ws: &Workspace,
    path: &Path,
    source: &str,
    at: usize,
    method: &str,
    buffers: &Buffers,
) -> Value {
    let Some(root) = path.parent() else {
        return Value::Null;
    };
    let mut repaired = String::new();
    let mut incomplete = false;
    let Ok(tokens) = marks(source)
        .or_else(|_| marks(&source[..at]))
        .or_else(|_| {
            incomplete = true;
            repaired.push_str(&source[..at]);
            repaired.push('"');
            marks(&repaired)
        })
    else {
        return Value::Null;
    };
    let tokens = &tokens[..tokens.len() - 1]; // remove EOF
    // PM rows are physical lines. Quoted keys can contain spaces, dots and
    // words such as "from", so only inspect parsed tokens in each slot.
    let rows = || pm::rows(source, tokens);
    let declarations = |kind: &'static str| {
        rows().filter(move |r| {
            r.len() >= 3 && top(source, r[0]) && r[0].text == kind && r[2].tag == Tag::String
        })
    };
    let start = source[..at].rfind('\n').map_or(0, |n| n + 1);
    let end = source[at..].find('\n').map_or(source.len(), |n| at + n);
    let row = &tokens[tokens.partition_point(|t| t.span.start < start)
        ..tokens.partition_point(|t| t.span.start < end)];
    let i = row.partition_point(|t| t.span.end < at || (t.span.end == at && t.tag == Tag::Symbol));
    let prev = &row[..i];
    let word = row.get(i).copied().filter(|t| t.span.start <= at);
    let completion = method == "textDocument/completion";
    let mapping = i >= 3 && i % 2 == 1 && row[0].text == "map";
    if completion
        && (!mapping
            && word.is_some_and(|t| t.tag == Tag::String && t.span.start < at && at < t.span.end)
            || word.is_none()
                && source[prev.last().map_or(start, |t| t.span.end)..at].contains("//"))
    {
        return Value::Null;
    }
    let indented = source[start..end]
        .trim_start_matches('\u{feff}')
        .starts_with([' ', '\t']);
    let header = if indented {
        rows()
            .rev()
            .find(|r| r[0].span.start < start && top(source, r[0]))
            .unwrap_or_default()
    } else {
        row
    };
    let block = header.first().map_or("", |t| t.text);
    let field = row.first().map_or("", |t| t.text);
    let entry = match block {
        "entry" => Some(header),
        "export" if header.len() >= 4 && header[2].text == "from" => {
            let name = key(header[3]);
            declarations("entry").find(|r| key(r[1]) == name)
        }
        _ => None,
    };
    let file = entry
        .and_then(|r| r.get(2))
        .filter(|t| t.tag == Tag::String)
        .and_then(|&t| loader::asset_path(Path::new(MANIFEST), &key(t)).ok());
    let program = file
        .as_ref()
        .and_then(|file| loader::load_document(&root.join(file), Some(root), buffers).ok());
    let main = program.as_ref().map(|p| &p.modules[0]);
    let selected = || {
        header
            .get(5)
            .zip(program.as_ref())
            .map(|(&t, p)| selectors::collect(p, &key(t)))
            .unwrap_or_default()
    };
    let input = main.and_then(|m| m.file.inputs.iter().find(|v| v.name == field));
    if completion {
        let mut items = vec![];
        let mut add = |label: &str, detail: &str| {
            items.push(json!({"label":label,"detail":detail,"kind":14}))
        };
        let siblings = || {
            rows()
                .skip_while(|r| {
                    header
                        .first()
                        .is_none_or(|h| r[0].span.start <= h.span.start)
                })
                .take_while(|r| !top(source, r[0]))
                .filter(|r| !(start..end).contains(&r[0].span.start))
        };
        let taken: HashSet<_> = if indented && i == 0 {
            siblings().map(|r| r[0].text).collect()
        } else {
            HashSet::new()
        };
        let choices: &[&str] = match (indented, block, field, i) {
            (false, _, _, 0) => pm::DECLARATIONS,
            (false, "export", _, 2) => &["from"],
            (false, "export", _, 3) if prev[2].text == "from" => {
                for r in declarations("entry") {
                    add(r[1].text, r[2].text)
                }
                &[]
            }
            (false, "export", _, 5) if prev[4].text == "." => {
                if let Some(p) = &program {
                    for name in p.group_names() {
                        add(&spelling(name), "PF output group")
                    }
                }
                &[]
            }
            (true, "entry", _, 0) => {
                if let Some(m) = main {
                    for v in &m.file.inputs {
                        if !taken.contains(v.name.as_str()) {
                            add(&v.name, &v.ty.text)
                        }
                    }
                }
                &[]
            }
            (true, "entry", _, 1) if input.is_some() => &["="],
            (true, "entry", _, 2) if prev[1].text == "=" => {
                if let (Some(v), Some(m)) = (input, main) {
                    if v.ty.text == "Bool" {
                        add("true", "Bool");
                        add("false", "Bool");
                    } else {
                        let span = v.default.span;
                        let value = match &v.default.kind {
                            crate::ast::Kind::Number(n) => n.as_str(),
                            _ => &m.source[span.start..span.end],
                        };
                        add(value, "PF input default");
                    }
                }
                &[]
            }
            (true, "typst", _, 0) => &["inputs", "fonts"],
            (true, "export", _, 0) => pm::EXPORT_FIELDS,
            (true, "export", "format", 1) => pm::FORMATS,
            (true, "export", "format", 2) if prev[1].text == "x4" => {
                for r in declarations("profile") {
                    add(r[1].text, "ICC profile")
                }
                &[]
            }
            (true, "export", "files", 1) => &["group", "item"],
            (true, "export", "map" | "part", 1) | (true, "export", "take", _) => {
                let used: HashSet<_> = row
                    .iter()
                    .enumerate()
                    .skip(1)
                    .filter(|(j, _)| *j != i)
                    .map(|(_, &t)| key(t))
                    .collect();
                if field == "take" {
                    for &name in pm::CATEGORIES {
                        if !used.contains(name) {
                            add(name, "PM category")
                        }
                    }
                }
                if program.is_some() {
                    let selectors = selected();
                    if field == "part" {
                        for name in selectors.parts {
                            add(&spelling(&name), "PF part instance")
                        }
                    } else {
                        for (name, kind) in selectors.marks {
                            if field != "take"
                                || !used.contains(&name) && !pm::CATEGORIES.contains(&name.as_str())
                            {
                                add(
                                    &spelling(&name),
                                    &format!(
                                        "PF {kind} · {}",
                                        process::inferred(&name, None).unwrap_or("custom process")
                                    ),
                                )
                            }
                        }
                    }
                }
                &[]
            }
            (true, "export", "map", n) if n.is_multiple_of(2) => {
                let name = key(prev[1]);
                for &option in pm::MAP_FIELDS {
                    if !row
                        .iter()
                        .enumerate()
                        .skip(2)
                        .step_by(2)
                        .any(|(j, t)| j != i && t.text == option)
                        && !siblings().any(|r| {
                            r.len() >= 2
                                && r[0].text == "map"
                                && key(r[1]) == name
                                && r.iter().skip(2).step_by(2).any(|t| t.text == option)
                        })
                    {
                        add(option, "PM mapping")
                    }
                }
                &[]
            }
            (true, "export", "map", _) if mapping => {
                let mark = key(prev[1]);
                let option = prev[i - 1].text;
                let selection = selected();
                let kind = selection.marks.get(&mark).copied();
                let mut values = std::collections::BTreeSet::new();
                if option == "process" {
                    let inferred = process::inferred(&mark, None);
                    for name in inferred
                        .into_iter()
                        .chain(process::PROCESS_NAMES.iter().copied())
                    {
                        if kind.is_some_and(|k| {
                            k != "mark" && !process::process_matches(name, &mark, k == "path")
                        }) {
                            continue;
                        }
                        if values.insert(name.to_owned()) {
                            add(
                                &json!(name).to_string(),
                                if Some(name) == inferred {
                                    "Default process"
                                } else {
                                    "ISO 19593-1 process"
                                },
                            );
                        }
                    }
                } else if matches!(option, "layer" | "spot" | "colorant") {
                    let label = process::path_label(&mark);
                    let default = match option {
                        "spot" => process::technical_spot(&mark, label),
                        "colorant" => "Default",
                        _ => label,
                    };
                    values.insert(default.to_owned());
                    if option == "colorant" {
                        values.extend(selection.inks)
                    }
                    for other in
                        rows().filter(|r| r[0].text == "map" && r.len() >= 4 && key(r[1]) == mark)
                    {
                        for pair in other[2..].as_chunks::<2>().0 {
                            if pair[0].text == option
                                && pair[1].tag == Tag::String
                                && !(pair[1].span.start <= at && at <= pair[1].span.end)
                            {
                                values.insert(key(pair[1]));
                            }
                        }
                    }
                    for value in values {
                        if option != "layer" && matches!(value.as_str(), "All" | "None")
                            || option == "spot" && crate::ir::PROCESS.contains(&value.as_str())
                        {
                            continue;
                        }
                        add(
                            &json!(value).to_string(),
                            &format!("PDF {option} for {mark}"),
                        );
                    }
                }
                &[]
            }
            _ => &[],
        };
        for &name in choices {
            if name == "map" || !taken.contains(name) {
                add(name, hint(name).unwrap_or("PM option"))
            }
        }
        if mapping && let Some(t) = word.filter(|t| t.tag == Tag::String) {
            let span = Span {
                start: t.span.start,
                end: if incomplete { at } else { t.span.end },
            };
            for item in &mut items {
                item["textEdit"] = json!({"range":range(source,span),"newText":item["label"]});
            }
        }
        return Value::Array(items);
    }
    let Some(word) = word.filter(|t| matches!(t.tag, Tag::Name | Tag::String)) else {
        return Value::Null;
    };
    if word.span.end > source.len() {
        return Value::Null;
    }
    let name = key(word);
    let role_here = role(source, row, i);
    let decl = declarations(role_here).find(|r| key(r[1]) == name);
    let uri = ws.uri(root, Path::new(path.file_name().unwrap_or_default()));
    if method == "textDocument/references" {
        let mut refs = Vec::new();
        for r in rows() {
            for (j, &t) in r.iter().enumerate() {
                if matches!(t.tag, Tag::Name | Tag::String)
                    && key(t) == name
                    && role(source, r, j) == role_here
                    && (role_here != "group" || key(r[3]) == key(row[3]))
                {
                    refs.push(json!({"uri":uri,"range":range(source,t.span)}))
                }
            }
        }
        return Value::Array(refs);
    }
    let input = input.filter(|_| indented && block == "entry" && i == 0);
    let group = program
        .as_ref()
        .filter(|_| role_here == "group")
        .and_then(|p| {
            p.group_names()
                .zip(&p.modules[0].file.entry.as_ref()?.emits)
                .find(|(n, _)| *n == name)
                .map(|(_, e)| e.span)
        });
    if method == "textDocument/hover" {
        let detail = input
            .map(|x| format!("input {}: {}", x.name, x.ty.text))
            .or_else(|| {
                group.map(|_| {
                    let hints = selected();
                    let mut summary = format!("output group {name}");
                    for (label, list) in [
                        ("Marks", hints.marks.into_keys().collect::<Vec<_>>()),
                        ("Parts", hints.parts.into_iter().collect()),
                        ("Inks", hints.inks.into_iter().collect()),
                    ] {
                        if !list.is_empty() {
                            summary.push_str(&format!("\n{label} · {}", list.join(", ")))
                        }
                    }
                    summary
                })
            })
            .or_else(|| {
                if field == "map" && i >= 2 && i.is_multiple_of(2) {
                    return hint(&name).map(str::to_owned);
                }
                if (field == "map" && i == 1) || (field == "take" && i > 0) {
                    let hints = selected();
                    let kind = hints.marks.get(&name)?;
                    return Some(format!(
                        "PF {kind} · {name}\nDefault process · {}",
                        process::inferred(&name, None).unwrap_or("specify a process in map")
                    ));
                }
                None
            })
            .or_else(|| decl.map(|w| format!("{} · {}", name, w[2].text)))
            .or_else(|| {
                (role_here == "field")
                    .then(|| hint(&name).map(str::to_owned))
                    .flatten()
            });
        return detail.map_or(Value::Null,|value| json!({"contents":{"kind":"plaintext","value":value},"range":range(source,word.span)}));
    }
    if let (Some(m), Some(span)) = (main, input.map(|x| x.span).or(group))
        && let Some(target) = ws.uri(root, &m.path)
    {
        return json!({"uri":target,"range":range(&m.source,span)});
    }
    if role_here == "path"
        && let Some(file) = file
        && let Some(uri) = ws.uri(root, &file)
    {
        return json!({"uri":uri,"range":range("",Span{start:0,end:0})});
    }
    if let Some(w) = decl {
        return json!({"uri":uri,"range":range(source,w[1].span)});
    }
    Value::Null
}
