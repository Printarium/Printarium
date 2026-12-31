//! Load only the modules reachable from an entry. Artwork requests stay lexical.
use crate::ast::{self, Span};
use crate::diagnostic::{self, Diagnostic};
use crate::syntax;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

mod paths;
use paths::Inputs;
pub use paths::resolve_path;
pub(crate) use paths::{
    Assets, PathSet, asset_path, editor_sources, entry_paths, folded, module_paths,
};

// Bundled modules use the same parser, imports and checker as local PF.
macro_rules! library {
    ($($path:literal),* $(,)?) => {
        pub(crate) const LIBRARY: &[(&str,&str)] = &[
            $((concat!("@", $path), include_str!(concat!("../library/", $path)))),*
        ];
    };
}
library!(
    "binding/perfect.pf",
    "binding/saddle.pf",
    "imposition/duplex.pf",
    "imposition/grid.pf",
    "layout/align.pf",
    "layout/pose.pf",
    "packaging/sleeve.pf",
);

#[derive(Debug)]
pub struct Program {
    pub root: PathBuf,
    /// Entry first. Each local import refers to a module index in this table.
    pub modules: Vec<Module>,
}

#[derive(Debug)]
pub struct Module {
    pub path: PathBuf,
    pub bundled: bool,
    pub source: String,
    pub file: ast::File,
    pub imports: HashMap<String, usize>,
    /// Direct bindings retain their defining module and original spelling.
    pub items: HashMap<String, (usize, String)>,
}

impl Module {
    pub(crate) fn variant<'a>(&'a self, name: &'a str) -> (Option<usize>, &'a str) {
        if let Some((prefix, tag)) = name.split_once('.') {
            (self.imports.get(prefix).copied(), tag)
        } else if let Some((id, tag)) = self.items.get(name) {
            (Some(*id), tag)
        } else {
            (None, name)
        }
    }
}

/// Inverse of the parser's mapping for importable PF module paths.
pub(crate) fn module_name(path: &str) -> String {
    let mut path = path.strip_suffix(".pf").unwrap_or(path);
    if let Some(rest) = path.strip_prefix('@') {
        return format!("std.{}", rest.replace('/', "."));
    }
    let mut prefix = String::new();
    if path.starts_with("../")
        || path.starts_with("./")
        || path.starts_with("std/")
        || path == "std"
    {
        prefix.push('.');
    }
    while let Some(rest) = path.strip_prefix("../") {
        prefix.push('.');
        path = rest;
    }
    prefix + &path.trim_start_matches("./").replace('/', ".")
}

fn import_path(module: &Module, path: &str) -> Result<PathBuf, String> {
    if path.starts_with('@') {
        Ok(path.into())
    } else {
        asset_path(&module.path, path)
    }
}

/// Complete an import even while the importing file is syntactically invalid.
/// Only a missing file permits fallback to a directory of the same name.
pub(crate) fn module_source(
    root: &Path,
    module: &Path,
    path: &str,
    buffers: &HashMap<PathBuf, String>,
) -> Option<String> {
    if path.starts_with('@') {
        return LIBRARY.iter().find(|m| m.0 == path).map(|m| m.1.to_owned());
    }
    let Ok(path) = asset_path(module, path) else {
        return Some(String::new());
    };
    let Ok((mut files, _)) = Inputs::new(&root.join(module), Some(root), buffers) else {
        return Some(String::new());
    };
    (!files.module_missing(&path)).then(|| files.source(&path).unwrap_or_default())
}

impl Program {
    pub(crate) fn group_names(&self) -> impl Iterator<Item = &str> {
        let entry = &self.modules[0];
        entry
            .file
            .entry
            .iter()
            .flat_map(|body| &body.emits)
            .filter_map(|item| {
                item.name
                    .as_deref()
                    .or_else(|| entry.path.file_stem()?.to_str())
            })
    }

    pub fn error(&self, id: usize, span: Span, message: &str) -> Diagnostic {
        let m = &self.modules[id];
        diagnostic::format(&m.path, &m.source, span, message)
    }
}

pub fn load(entry: &Path, root: Option<&Path>) -> Result<Program, Diagnostic> {
    load_with(entry, root, &HashMap::new())
}

/// Keys are absolute host paths. Buffers override disk content but cannot grant access.
pub fn load_with(
    entry: &Path,
    root: Option<&Path>,
    overlays: &HashMap<PathBuf, String>,
) -> Result<Program, Diagnostic> {
    load_graph(entry, root, overlays, true)
}

/// An open editor document may be a library module without an emit clause.
pub(crate) fn load_document(
    entry: &Path,
    root: Option<&Path>,
    overlays: &HashMap<PathBuf, String>,
) -> Result<Program, Diagnostic> {
    load_graph(entry, root, overlays, false)
}

fn load_graph(
    entry: &Path,
    root: Option<&Path>,
    overlays: &HashMap<PathBuf, String>,
    require_entry: bool,
) -> Result<Program, Diagnostic> {
    let (mut inputs, path) = Inputs::new(entry, root, overlays)?;
    let source = inputs.source(&path)?;
    let first = parse_module(path.clone(), source, false)?;
    if require_entry && first.file.entry.is_none() {
        let end = first.source.len();
        return Err(diagnostic::format(
            &path,
            &first.source,
            Span { start: end, end },
            "missing emit in entry file",
        ));
    }
    let mut program = Program {
        root: inputs.root.clone(),
        modules: vec![first],
    };
    let mut ids = HashMap::from([(path, 0)]);
    let mut visiting = HashSet::from([0]);
    // Each frame records the next import, so long chains never recurse on the host stack.
    let mut stack = vec![(0usize, 0usize)];
    while let Some((id, next)) = stack.last_mut() {
        let id = *id;
        let module = &program.modules[id];
        let Some(import) = module.file.imports.get(*next) else {
            stack.pop();
            visiting.remove(&id);
            continue;
        };
        let index = *next;
        *next += 1;
        let mut import = import.clone();
        let alias = import.alias.clone();
        if module.imports.contains_key(&alias) || module.items.contains_key(&alias) {
            return Err(program.error(
                id,
                import.alias_span,
                &format!("duplicate import name {alias}, use 'as' to choose another name"),
            ));
        }
        if alias == "__prelude" {
            return Err(program.error(id, import.alias_span, "reserved import alias __prelude"));
        }
        let builtin = import.path.starts_with('@');
        let mut site = import.path_span;
        let mut path =
            import_path(module, &import.path).map_err(|msg| program.error(id, site, &msg))?;
        // Prefer an actual PF module. Only an absent source module allows
        // 'from folder import child' to bind folder/child.pf as a module.
        if let Some(name) = &import.member
            && !ids.contains_key(&path)
            && if builtin {
                !LIBRARY.iter().any(|m| m.0 == import.path)
            } else {
                inputs.module_missing(&path)
            }
        {
            import.path = format!("{}/{name}.pf", import.path.trim_end_matches(".pf"));
            import.member = None;
            site = import.name_span;
            path =
                import_path(module, &import.path).map_err(|msg| program.error(id, site, &msg))?;
        }
        let at = |message: String| program.error(id, site, &message);
        let target_id = if let Some(&other) = ids.get(&path) {
            if builtin != program.modules[other].bundled {
                return Err(at("ambiguous local and bundled import".into()));
            }
            if visiting.contains(&other) {
                let mut chain: Vec<_> = stack
                    .iter()
                    .skip_while(|(m, _)| *m != other)
                    .map(|(m, _)| program.modules[*m].path.display().to_string())
                    .collect();
                chain.push(path.display().to_string());
                return Err(at(format!("import cycle: {}", chain.join(" → "))));
            }
            other
        } else {
            if ids.len() >= 2048 {
                return Err(at("module count limit exceeded".into()));
            }
            let source = if builtin {
                LIBRARY
                    .iter()
                    .find(|m| m.0 == import.path)
                    .ok_or_else(|| {
                        at(format!(
                            "unknown library module {}",
                            module_name(&import.path)
                        ))
                    })?
                    .1
                    .to_owned()
            } else {
                inputs.source(&path).map_err(at)?
            };
            let new_id = program.modules.len();
            let mut m = parse_module(path.clone(), source, true)?;
            m.bundled = builtin;
            program.modules.push(m);
            ids.insert(path, new_id);
            visiting.insert(new_id);
            stack.push((new_id, 0));
            new_id
        };
        let module = &mut program.modules[id];
        if let Some(name) = &import.member {
            module.items.insert(alias, (target_id, name.clone()));
        } else {
            module.imports.insert(alias, target_id);
        }
        module.file.imports[index] = import;
    }
    // Parse the bundled, import-free prelude with the same syntax as project code.
    let id = program.modules.len();
    let mut prelude = parse_module(
        "@prelude.pf".into(),
        include_str!("../library/prelude.pf").into(),
        true,
    )?;
    prelude.bundled = true;
    for m in &mut program.modules {
        m.imports.insert("__prelude".into(), id);
    }
    program.modules.push(prelude);
    Ok(program)
}

fn parse_module(path: PathBuf, source: String, imported: bool) -> Result<Module, Diagnostic> {
    let at = |e: ast::Error| e.locate(&path, &source);
    let file = syntax::parse(&source).map_err(at)?;
    if let Some(entry) = &file.entry
        && imported
    {
        return Err(diagnostic::format(
            &path,
            &source,
            entry.emits[0].expr.span,
            "only the entry file can contain emit",
        ));
    }
    Ok(Module {
        path,
        bundled: false,
        source,
        file,
        imports: HashMap::new(),
        items: HashMap::new(),
    })
}

#[cfg(test)]
mod tests;
