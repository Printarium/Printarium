//! PF imports use dotted identifiers. PM entry paths remain quoted filenames.
//! Only inspect the directory or module explicitly selected by the user.
use super::features;
use super::workspace::range;
use crate::ast::Span;
use crate::syntax::lexer::{Tag, Token, marks};
use crate::{loader, syntax};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

pub(super) fn complete(
    path: &Path,
    root: Option<&Path>,
    buffers: &HashMap<PathBuf, String>,
    source: &str,
    at: usize,
    pm: bool,
) -> Option<Value> {
    if !pm {
        return imports(path, root, buffers, source, at);
    }
    let start = source[..at].rfind('\n').map_or(0, |p| p + 1);
    let line = source[start..].split('\n').next()?.trim_end_matches('\r');
    if !line.contains('"') {
        return None;
    }
    let closed = marks(line);
    let repaired = format!("{}\"", &source[start..at]);
    let open = closed.is_err();
    let tokens = closed.or_else(|_| marks(&repaired)).ok()?;
    let index = tokens.iter().position(|t| {
        t.tag == Tag::String && t.span.start < at - start && at - start < t.span.end
    })?;
    let token = tokens[index];
    if !(index == 2 && tokens[0].text == "entry") {
        if tokens[0].text == "map" {
            return None;
        }
        return Some(Value::Null);
    }
    let span = Span {
        start: start + token.span.start + 1,
        end: start + token.span.end - 1,
    };
    let prefix = &source[span.start..at];
    let normalized = prefix.nfc().collect::<String>();
    let replace = range(source, span);
    let mut results = Vec::new();
    let mut add = |name: &str, dir: bool| {
        if name.starts_with(prefix) || name.nfc().collect::<String>().starts_with(&normalized) {
            let text = if open && !dir {
                format!("{name}\"")
            } else {
                name.to_string()
            };
            results.push(json!({"label":name, "kind":if dir {19} else {17},
                "textEdit":{"range":replace, "newText":text}}));
        }
    };
    if let Ok((root, module)) = loader::entry_paths(path, root) {
        let dir = prefix.rfind('/').map_or("", |i| &prefix[..=i]);
        for (name, folder) in loader::module_paths(&root, &module, dir, buffers) {
            let slash = if folder { "/" } else { "" };
            add(&format!("{dir}{name}{slash}"), folder);
        }
    }
    Some(Value::Array(results))
}

struct Modules<'a> {
    root: PathBuf,
    module: PathBuf,
    buffers: &'a HashMap<PathBuf, String>,
}

impl Modules<'_> {
    fn options(&self, dotted: &str, members: bool) -> Vec<Value> {
        let rest = dotted.trim_start_matches('.');
        if !rest.is_empty() && !rest.split('.').all(syntax::identifier) {
            return vec![];
        }
        let path = syntax::module_path(dotted);
        if members
            && path.ends_with(".pf")
            && let Some(source) =
                loader::module_source(&self.root, &self.module, &path, self.buffers)
        {
            return syntax::parse(&source)
                .ok()
                .filter(|file| file.entry.is_none())
                .map(|file| features::import_members(&source, &file))
                .unwrap_or_default();
        }
        // A directory in "from pkg import ..." contributes immediate modules
        // only. An unfinished dotted path may continue into another directory.
        let mut directory = path.trim_end_matches(".pf").to_owned();
        if !directory.is_empty() && !directory.ends_with(['/', '@']) {
            directory.push('/');
        }
        let mut names = BTreeMap::new();
        if directory.starts_with('@') {
            for (path, _) in loader::LIBRARY {
                if let Some(file) = path.strip_prefix(&directory) {
                    let (name, dir) = file
                        .split_once('/')
                        .map_or((file.trim_end_matches(".pf"), false), |(head, _)| {
                            (head, true)
                        });
                    names.insert(name.to_owned(), dir);
                }
            }
        } else {
            for (file, dir) in
                loader::module_paths(&self.root, &self.module, &directory, self.buffers)
            {
                let name = if dir {
                    &file
                } else {
                    file.strip_suffix(".pf").unwrap_or(&file)
                };
                if syntax::identifier(name) && name != "__prelude" {
                    names.insert(name.to_owned(), dir);
                }
            }
            if dotted.is_empty() {
                names.insert("std".to_owned(), true);
            }
        }
        names
            .into_iter()
            .filter(|(_, dir)| !members || !dir)
            .map(|(name, dir)| {
                json!({"label":name,"kind":if dir {19} else {9},
                "detail":if dir {"PF package"} else {"PF module"}})
            })
            .collect()
    }
}

fn dotted(tokens: &[Token<'_>]) -> String {
    tokens.iter().map(|t| t.text).collect()
}

fn imports(
    path: &Path,
    root: Option<&Path>,
    buffers: &HashMap<PathBuf, String>,
    source: &str,
    at: usize,
) -> Option<Value> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let start = source[..at].trim_end_matches(word).len();
    let end = source.len() - source[at..].trim_start_matches(word).len();
    let prefix = &source[start..at];
    let before = &source[..start];
    let row = before.rsplit('\n').next()?.trim_start_matches('\u{feff}');
    let input = if row.starts_with("import") || row.starts_with("from") {
        row
    } else {
        // A parenthesized from-list can contain comments, implicit commas
        // and blank lines. Use layout to decide where the active slot starts.
        let first = before.rfind("\nfrom").map_or(0, |i| i + 1);
        let block = before[first..].trim_start_matches('\u{feff}');
        if !block.starts_with("from")
            || !block.lines().next()?.contains('(')
            || block
                .lines()
                .any(|line| line.split("//").next().unwrap().contains(')'))
        {
            return None;
        }
        block
    };
    let probe = format!("{input}_");
    let line = features::completion_line(&probe);
    let (hole, row) = line.split_last()?;
    if hole.span.start != input.len() || !matches!(row.first()?.text, "from" | "import") {
        return None;
    }
    let (root, module) = loader::entry_paths(path, root).ok()?;
    let modules = Modules {
        root,
        module,
        buffers,
    };
    let from = row[0].text == "from";
    let split = row.iter().position(|t| t.text == "import");
    let list = &row[split.map_or(1, |i| i + 1)..];
    let list = if list.first().is_some_and(|t| t.text == "(") {
        &list[1..]
    } else {
        list
    };
    let part = list.rsplit(|t| t.text == ",").next()?;
    let keyword = |text| vec![json!({"label":text,"kind":14,"detail":"PF keyword"})];
    let mut items = if part.iter().any(|t| matches!(t.text, "as" | ")" | "*")) {
        vec![]
    } else if !part.is_empty()
        && (part.last()?.tag == Tag::Name
            || split.is_none()
                && input.ends_with([' ', '\t'])
                && part.iter().all(|t| matches!(t.text, "." | "..")))
    {
        keyword(if split.is_none() { "import" } else { "as" })
    } else if from && let Some(i) = split {
        let used: HashSet<_> = list
            .split(|t| t.text == ",")
            .filter_map(|part| part.first().map(|t| t.text))
            .collect();
        let mut options = modules.options(&dotted(&row[1..i]), true);
        options.retain(|item| !used.contains(item["label"].as_str().unwrap()));
        options
    } else {
        let path = dotted(part);
        if !from && path.starts_with('.') {
            vec![]
        } else {
            let dir = if path.trim_start_matches('.').is_empty() {
                &path
            } else {
                path.strip_suffix('.').unwrap_or(&path)
            };
            modules.options(dir, false)
        }
    };
    let replace = range(source, Span { start, end });
    items.retain_mut(|item| {
        let name = item["label"].as_str().unwrap();
        if !name.starts_with(prefix) {
            return false;
        }
        let suffix = match item["kind"].as_u64() {
            Some(19) if !source[end..].starts_with('.') => ".",
            Some(14) if !source[end..].starts_with([' ', '\t']) => " ",
            _ => "",
        };
        item["textEdit"] = json!({"range":replace, "newText":format!("{name}{suffix}")});
        true
    });
    Some(Value::Array(items))
}
