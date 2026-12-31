//! Resolve a spelling to its defining module and scope before proposing edits.
mod pf;
use super::{
    marks,
    workspace::{Workspace, range},
};
use crate::{
    ast::Span,
    check, loader,
    pm::{key, top},
    syntax::lexer::{self, Tag},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
enum Role {
    Function,
    Type,
    Variant,
    Field(String),
    Parameter(String),
    Alias,
    Generic(usize),
    Local(usize),
    Input,
    Group,
    Entry,
    Export,
    Profile,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Symbol {
    path: PathBuf,
    role: Role,
}

struct Hit {
    symbol: Symbol,
    span: Span,
    declaration: bool,
    implicit_module: bool,
}

impl Hit {
    fn new(path: &Path, role: Role, span: Span, declaration: bool) -> Self {
        Self {
            symbol: Symbol {
                path: path.into(),
                role,
            },
            span,
            declaration,
            implicit_module: false,
        }
    }
}

fn pm(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "pm")
}

fn find_pm(path: &Path, source: &str, name: &str) -> Option<Vec<Hit>> {
    let tokens = lexer::marks(source).ok()?;
    let rows = || crate::pm::rows(source, &tokens[..tokens.len() - 1]);
    let mut entries = HashMap::new();
    for r in rows() {
        if top(source, r[0])
            && r[0].text == "entry"
            && r.len() >= 3
            && r[2].tag == Tag::String
            && let Ok(file) = loader::asset_path(path, &key(r[2]))
        {
            entries.insert(key(r[1]), file);
        }
    }
    let mut hits = Vec::new();
    let mut entry = None;
    let mut block = "";
    for row in rows() {
        let header = top(source, row[0]);
        if header {
            block = row[0].text;
            entry = match block {
                "entry" => row.get(1),
                "export" => row.get(3),
                _ => None,
            }
            .and_then(|&t| entries.get(&key(t)));
        }
        for (i, &t) in row.iter().enumerate() {
            if key(t) != name {
                continue;
            }
            let (file, role, decl) = match (crate::pm::role(source, row, i), entry) {
                ("entry", _) => (path, Role::Entry, block == "entry"),
                ("profile", _) if header || block == "export" => (path, Role::Profile, header),
                ("export", _) => (path, Role::Export, true),
                ("group", Some(file)) => (file.as_path(), Role::Group, false),
                ("field", Some(file)) if !header && block == "entry" => {
                    (file.as_path(), Role::Input, false)
                }
                _ => continue,
            };
            hits.push(Hit::new(file, role, t.span, decl));
        }
    }
    Some(hits)
}

type Buffers = HashMap<PathBuf, String>;

fn find(
    root: &Path,
    path: &Path,
    source: &str,
    name: &str,
    buffers: &Buffers,
    verify_owner: Option<&Path>,
) -> Option<Vec<Hit>> {
    // A broken source cannot provide a dependency graph. Keep unrelated
    // drafts editable, but refuse to skip a possible direct import.
    let unrelated_draft = || {
        let target = verify_owner?;
        if target == path {
            return None;
        }
        let possible = if pm(path) {
            source.contains(target.file_name()?.to_str()?)
        } else if let Ok(imports) = crate::syntax::imports(source) {
            let stem = target.file_stem()?.to_str()?;
            imports.iter().any(|item| {
                !item.path.starts_with('@')
                    && (Path::new(&item.path).file_stem() == target.file_stem()
                        || item.member.as_deref() == Some(stem))
            })
        } else {
            source.contains(target.file_stem()?.to_str()?)
        };
        (!possible).then(Vec::new)
    };
    if pm(path) {
        return find_pm(path, source, name).or_else(unrelated_draft);
    }
    let Ok(p) = loader::load_document(&root.join(path), Some(root), buffers) else {
        return unrelated_draft();
    };
    if let Some(owner) = verify_owner {
        if !p.modules.iter().any(|m| m.path == owner) {
            return Some(Vec::new());
        }
        // The checker stops at the first type error. Unobserved members
        // and patterns beyond it could otherwise silently escape a rename.
        check::check(&p).ok()?;
    }
    (p.modules[0].source == source).then(|| pf::find(&p, name))
}

fn valid(symbol: &Symbol, new: &str) -> bool {
    if pm(&symbol.path) {
        return !new.is_empty() && new.trim() == new && !new.chars().any(char::is_control);
    }
    if !crate::syntax::identifier(new) || matches!(new, "_" | "__prelude") {
        return false;
    }
    match symbol.role {
        Role::Function | Role::Type | Role::Variant => {
            !check::is_type(new) && check::builtin("", new).is_none()
        }
        _ => true,
    }
}

fn replacement(path: &Path, old: &str, new: &str) -> String {
    if pm(path)
        && (old.starts_with('"')
            || !lexer::marks(new)
                .is_ok_and(|ts| ts.len() == 2 && ts[0].tag == Tag::Name && ts[0].text == new))
    {
        json!(new).to_string()
    } else {
        new.into()
    }
}

fn failed(message: &str) -> Value {
    json!({"error":message})
}

pub(super) fn query(
    ws: &Workspace,
    method: &str,
    params: &Value,
    path: &Path,
    source: &str,
    at: usize,
) -> Option<Value> {
    let rename = method == "textDocument/rename";
    let root = ws.root(path)?;
    let local = loader::entry_paths(path, Some(root)).ok()?.1;
    let lex = if pm(path) { lexer::marks } else { lexer::lex };
    let words = lex(source).ok()?;
    let i = words.iter().position(|t| {
        matches!(t.tag, Tag::Name | Tag::String) && t.span.start <= at && at <= t.span.end
    })?;
    let token = words[i];
    let name = key(token);
    let hits = if pm(path) {
        find_pm(&local, source, &name)?
    } else {
        if token.tag == Tag::String {
            return None;
        }
        let p = loader::load_document(path, Some(root), &ws.buffers).ok()?;
        if p.modules[0].source != source {
            return None;
        }
        let hits = pf::find(&p, &name);
        if method == "textDocument/definition"
            && let Some((id, span)) = pf::import_definition(&p, token, &hits)
        {
            let module = &p.modules[id];
            if module.bundled {
                return Some(Value::Null);
            }
            let uri = ws.uri(root, &module.path)?;
            return Some(json!({"uri":uri,"range":range(&module.source,span)}));
        }
        hits
    };
    let at_cursor = hits.iter().find(|h| h.span == token.span)?;
    let target = &at_cursor.symbol;
    let uri = ws.uri(root, &target.path)?;
    // F12 and prepareRename only need the defining document.
    let (definition, definition_source) = if target.path == local {
        (
            hits.iter()
                .find(|h| h.declaration && h.symbol == *target)?
                .span,
            source.to_owned(),
        )
    } else {
        let p = loader::load_document(&root.join(&target.path), Some(root), &ws.buffers).ok()?;
        let decl = pf::find(&p, &name)
            .into_iter()
            .find(|h| h.declaration && h.symbol == *target)?;
        (decl.span, p.modules.into_iter().next()?.source)
    };
    if method == "textDocument/definition" {
        return Some(json!({"uri":uri,"range":range(&definition_source,definition)}));
    }
    if method == "textDocument/prepareRename" {
        return Some(json!({"placeholder":name,"range":range(source,token.span)}));
    }
    let new = params["newName"].as_str().unwrap_or_default();
    if rename && !valid(target, new) {
        return Some(failed("Choose a valid, non-reserved name for this symbol."));
    }
    let files = match target.role {
        Role::Local(_)
        | Role::Generic(_)
        | Role::Alias
        | Role::Entry
        | Role::Profile
        | Role::Export => BTreeMap::from([(path.to_owned(), source.to_owned())]),
        _ => match ws.sources(root) {
            Some(files) => files,
            None if rename => {
                return Some(failed(
                    "Could not inspect every project source. Open a smaller project folder and try again.",
                ));
            }
            None => return None,
        },
    };
    let mut references = Vec::new();
    let mut edits = BTreeMap::new();
    let mut overlay = if rename {
        ws.buffers.clone()
    } else {
        Buffers::new()
    };
    let mut changed = Vec::new();
    let mut found = false;
    for (abs, text) in files {
        let file = loader::entry_paths(&abs, Some(root)).ok()?.1;
        if file != target.path {
            let possible = match target.role {
                Role::Input | Role::Group => pm(&file),
                _ => !pm(&file) && text.contains("import"),
            };
            if !possible || !text.contains(&name) {
                continue;
            }
        }
        let verify = rename.then_some(target.path.as_path());
        let Some(list) = find(root, &file, &text, &name, &ws.buffers, verify) else {
            if rename {
                return Some(failed(
                    "A source that may refer to this symbol contains errors. Fix it before renaming.",
                ));
            }
            continue;
        };
        let sites: Vec<_> = list.iter().filter(|h| h.symbol == *target).collect();
        if sites.is_empty() {
            continue;
        }
        found |= sites.iter().any(|h| h.declaration);
        let uri = ws.uri(root, &file)?;
        if !rename {
            for site in sites {
                // An explicit alias navigates to the export, but its own
                // declaration still belongs to the local reference set.
                if site.declaration && params["context"]["includeDeclaration"] == false {
                    continue;
                }
                references.push(json!({"uri":uri,"range":range(&text,site.span)}));
            }
            continue;
        }
        let mut replacements = Vec::new();
        let mut edited = String::new();
        let mut end = 0;
        let mut expected = Vec::new();
        for hit in sites {
            let span = hit.span;
            let old = &text[span.start..span.end];
            let (insert, prefix) = if hit.implicit_module && old != new {
                // Keep the module path intact when introducing a local name.
                (format!("{old} as {new}"), old.len() + " as ".len())
            } else {
                (replacement(&file, old, new), 0)
            };
            edited.push_str(&text[end..span.start]);
            expected.push(edited.len() + prefix);
            edited.push_str(&insert);
            end = span.end;
            replacements.push(json!({"range":range(&text,span),"newText":insert}));
        }
        edited.push_str(&text[end..]);
        edits.insert(uri, replacements);
        overlay.insert(abs.clone(), edited);
        changed.push((abs, file, expected));
    }
    if !rename {
        return Some(Value::Array(references));
    }
    if !found {
        return Some(failed("The declaration is outside the editable project."));
    }
    // Recheck every changed source against one overlay. A type-correct result
    // can still capture an existing use, so compare the resolved sites too.
    for (abs, file, expected) in changed {
        let text = &overlay[&abs];
        let checked = if pm(&file) {
            marks::validate(&abs, text, &overlay)
        } else {
            loader::load_document(&abs, Some(root), &overlay).and_then(|p| check::check(&p))
        };
        if let Err(e) = checked {
            return Some(failed(&format!(
                "Rename would leave {} invalid: {}",
                file.display(),
                e.message
            )));
        }
        let updated = find(root, &file, text, new, &overlay, None)?;
        let actual = updated
            .iter()
            .filter(|h| h.symbol == *target)
            .map(|h| h.span.start);
        if !actual.eq(expected) {
            return Some(failed(
                "The new name would change the meaning of an existing reference.",
            ));
        }
    }
    Some(json!({"changes":edits}))
}
