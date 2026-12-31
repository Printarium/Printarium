//! Import edits are local to the open document. Never rewrite through a
//! comment or remove a binding while the program has unresolved references.
use super::workspace::range;
use crate::ast::{Import, Span};
use crate::check::Export;
use crate::syntax::lexer::{Tag, lex};
use crate::{check, loader, syntax};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

type Buffers = HashMap<PathBuf, String>;

pub(super) fn hints(module: &loader::Module) -> Vec<Value> {
    let imports = &module.file.imports;
    let Some(last) = imports.last() else {
        return vec![];
    };
    let source = &module.source;
    let Ok(words) = lex(&source[last.span.end..]) else {
        return vec![];
    };
    let mut used = HashSet::new();
    for (i, t) in words.iter().enumerate() {
        if t.tag != Tag::Name || i > 0 && words[i - 1].text == "." {
            continue;
        }
        let next = words[i + 1].text;
        let previous = i.checked_sub(1).map(|j| words[j].text);
        let label = next == "=" && matches!(previous, Some("emit" | "(" | ","));
        if module.imports.contains_key(t.text) && next == "."
            || module.items.contains_key(t.text) && !label && !matches!(next, ":" | ".")
        {
            used.insert(t.text);
        }
    }
    imports
        .iter()
        .filter(|i| !used.contains(i.alias.as_str()))
        .take(64)
        .map(|i| {
            json!({"range":range(source, i.alias_span),"severity":4,"tags":[1],
            "source":"prtm","code":"unused-import","data":i.alias,"message":format!("Unused import {}", i.alias)})
        })
        .collect()
}

fn eol(source: &str) -> &'static str {
    if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn line_end(source: &str, pos: usize) -> usize {
    source[pos..]
        .find('\n')
        .map_or(source.len(), |n| pos + n + 1)
}

fn declaration(
    source: &str,
    group: &[Import],
    skip: &HashSet<&str>,
    sort: bool,
) -> Option<(Span, String)> {
    let mut span = group[0].span;
    if source[span.start..span.end].contains("//") {
        return None;
    }
    let from = source[span.start..].starts_with("from");
    let mut names = group
        .iter()
        .filter(|i| !skip.contains(i.alias.as_str()))
        .map(|i| {
            let start = if from {
                i.name_span.start
            } else {
                i.path_span.start
            };
            source[start..i.alias_span.end].to_owned()
        })
        .collect::<Vec<_>>();
    if names.is_empty() {
        let end = line_end(source, span.end);
        if source[span.end..end].trim().is_empty() {
            span.end = end
        }
        return Some((span, String::new()));
    }
    if sort {
        names.sort()
    }
    let path = group[0].path_span;
    let mut text = if from {
        format!("from {} import ", &source[path.start..path.end])
    } else {
        "import ".into()
    };
    if from && source[span.start..span.end].contains('\n') {
        let nl = eol(source);
        text.push_str(&format!("({nl}  {},{nl})", names.join(&format!(",{nl}  "))));
    } else {
        text.push_str(&names.join(", "));
    }
    Some((span, text))
}

pub(super) fn remove(source: &str, site: Span) -> Option<Value> {
    let imports = syntax::imports(source).ok()?;
    for group in imports.chunk_by(|a, b| a.span == b.span) {
        if let Some(name) = group.iter().find(|i| i.alias_span == site) {
            let (span, text) =
                declaration(source, group, &HashSet::from([name.alias.as_str()]), false)?;
            return Some(json!({"range":range(source,span),"newText":text}));
        }
    }
    None
}

pub(super) fn organize(source: &str, published: &[Value]) -> Option<Vec<Value>> {
    let file = syntax::parse(source).ok()?;
    let skip = published
        .iter()
        .filter(|d| d["code"] == "unused-import")
        .filter_map(|d| d["data"].as_str())
        .collect();
    let mut edits = vec![];
    let mut block = Vec::new();
    let mut start = 0;
    let mut end = 0;
    let mut flush = |start: usize, end: usize, lines: &mut Vec<String>| {
        if start >= end {
            return;
        }
        lines.sort();
        let mut text = lines.join(eol(source));
        lines.clear();
        if !text.is_empty() && source[..end].ends_with('\n') {
            text.push_str(eol(source))
        }
        if text != source[start..end] {
            edits.push(json!({"range":range(source,Span{start,end}),"newText":text}));
        }
    };
    for group in file.imports.chunk_by(|a, b| a.span == b.span) {
        let span = group[0].span;
        let after = line_end(source, span.end);
        let comment = source[span.start..after].contains("//");
        if span.start != end || comment {
            flush(start, end, &mut block);
            end = span.start;
            start = end;
        }
        if comment {
            continue;
        }
        let (_, text) = declaration(source, group, &skip, true)?;
        if !text.is_empty() {
            block.push(text)
        }
        end = after;
    }
    flush(start, end, &mut block);
    (!edits.is_empty()).then_some(edits)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Module,
    Type,
    Function,
    Variant,
}

pub(super) struct Wanted<'a>(&'a str, Kind);

pub(super) fn wanted(issue: &crate::diagnostic::DiagnosticKind) -> Option<Wanted<'_>> {
    use crate::diagnostic::DiagnosticKind as Issue;
    let (name, kind) = match issue {
        Issue::Function(name) => (name, Kind::Function),
        Issue::Undefined(name) => (name, Kind::Variant),
        Issue::Type(name) => (name, Kind::Type),
        Issue::Module(name) => (name, Kind::Module),
        _ => return None,
    };
    syntax::identifier(name).then_some(Wanted(name, kind))
}

/// Convert an absolute workspace path to a legal import from this file.
fn relative(start: &Path, file: &Path) -> Option<String> {
    let start = start.parent()?;
    let parent = start.ancestors().find(|p| file.starts_with(p))?;
    let up = start.strip_prefix(parent).ok()?.components().count();
    let path = file.strip_prefix(parent).ok()?.to_str()?.replace('\\', "/");
    if !path.strip_suffix(".pf")?.split('/').all(syntax::identifier) {
        return None;
    }
    Some(loader::module_name(&format!("{}{path}", "../".repeat(up))))
}

/// Built only on explicit code-action queries about unresolved names.
#[derive(Default)]
pub(super) struct Index {
    modules: BTreeMap<String, Vec<(String, Kind)>>,
}

impl Index {
    pub(super) fn new(path: &Path, root: &Path, buffers: &Buffers) -> Self {
        let mut index = Self::default();
        for (file, text) in loader::LIBRARY {
            index.add(loader::module_name(file), text);
        }
        if let Some(files) = loader::editor_sources(root, buffers) {
            for (file, text) in files {
                if file != path
                    && let Some(name) = relative(path, &file)
                {
                    index.add(name, &text);
                }
            }
        }
        index
    }

    fn add(&mut self, name: String, source: &str) {
        let Ok(file) = syntax::parse(source) else {
            return;
        };
        if file.entry.is_some() {
            return;
        }
        let mut items = vec![];
        for (key, kind) in check::exported_names(&file) {
            if matches!(kind, Export::Record | Export::Choice) {
                items.push((key.to_owned(), Kind::Type));
            }
            if matches!(
                kind,
                Export::Function | Export::Record | Export::Variant { .. }
            ) {
                items.push((key.to_owned(), Kind::Function));
            }
            if matches!(kind, Export::Variant { nullary: true }) {
                items.push((key.to_owned(), Kind::Variant));
            }
        }
        self.modules.insert(name, items);
    }

    pub(super) fn suggest(
        &self,
        path: &Path,
        root: &Path,
        buffers: &Buffers,
        source: &str,
        Wanted(name, kind): Wanted<'_>,
    ) -> Vec<(String, Value)> {
        let Some(file) = syntax::parse(source).ok() else {
            return vec![];
        };
        let offset = file.imports.last().map_or_else(
            || source.len() - source.trim_start_matches('\u{feff}').len(),
            |i| line_end(source, i.span.end),
        );
        let mut options = BTreeSet::new();
        for (module, items) in &self.modules {
            if kind == Kind::Module {
                if module.rsplit('.').next() != Some(name) {
                    continue;
                }
                if module.starts_with('.') {
                    let parent = module.strip_suffix(name).unwrap();
                    let base = if parent.trim_matches('.').is_empty() {
                        parent
                    } else {
                        parent.trim_end_matches('.')
                    };
                    options.insert(format!("from {base} import {name}"));
                } else {
                    options.insert(format!("import {module}"));
                }
            } else if items.iter().any(|(n, k)| n == name && *k == kind) {
                options.insert(format!("from {module} import {name}"));
            }
        }
        let mut changes = buffers.clone();
        options
            .into_iter()
            .take(8)
            .filter_map(|statement| {
                let text = format!("{statement}{}", eol(source));
                let mut proposed = source.to_owned();
                proposed.insert_str(offset, &text);
                changes.insert(path.to_owned(), proposed);
                // Resolve candidates using the real graph. Reject cycles, wrong
                // case, conflicting declarations and inaccessible submodules.
                let p = loader::load_document(path, Some(root), &changes).ok()?;
                if check::editor_diagnostics(&p).iter().any(|d| {
                    d.path.as_ref() != p.modules[0].path
                        || d.span.start < offset + text.len()
                        || d.kind
                            .as_deref()
                            .and_then(wanted)
                            .is_some_and(|w| w.0 == name && w.1 == kind)
                        || matches!(
                            d.kind.as_deref(),
                            Some(crate::diagnostic::DiagnosticKind::Duplicate)
                        )
                }) {
                    return None;
                }
                let site = Span {
                    start: offset,
                    end: offset,
                };
                Some((
                    statement,
                    json!({"range":range(source,site),"newText":text}),
                ))
            })
            .collect()
    }
}
