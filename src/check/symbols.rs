//! Module-scoped nominal types, signatures and finite dependency graphs.
use super::*;
use crate::ast::{Data, File, Type};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Export {
    Private,
    Function,
    Record,
    Choice,
    Variant { nullary: bool },
}

/// Available before type resolution, including in incomplete editor graphs.
/// An imported name is local to the importer, never a re-export.
pub(crate) fn exported_names(file: &File) -> HashMap<&str, Export> {
    let mut names = HashMap::new();
    for f in &file.functions {
        names.insert(
            f.name.as_str(),
            if f.public {
                Export::Function
            } else {
                Export::Private
            },
        );
    }
    for d in &file.types {
        let public = !d.name.starts_with('_');
        let kind = match &d.data {
            Data::Record(_) => Export::Record,
            Data::Choice(variants) => {
                for (key, args) in variants {
                    let kind = if public && !key.starts_with('_') {
                        Export::Variant {
                            nullary: args.is_empty(),
                        }
                    } else {
                        Export::Private
                    };
                    names.insert(key.as_str(), kind);
                }
                Export::Choice
            }
        };
        names.insert(d.name.as_str(), if public { kind } else { Export::Private });
    }
    names
}

#[derive(Default)]
pub(super) struct Declarations {
    pub types: HashMap<String, usize>,
    pub functions: HashMap<String, (Target, Signature)>,
}

#[derive(Clone, Debug)]
pub(crate) enum Target {
    Function(usize, usize),
    Record,
    Variant(String),
    Builtin(&'static builtins::Builtin),
}

pub(crate) struct BoundCall {
    pub target: Target,
    // One key per supplied argument, in source order.
    pub keys: Vec<String>,
}

pub(crate) type Calls = HashMap<(usize, usize, usize), BoundCall>;

pub(super) fn no_cycles(
    program: &Program,
    id: usize,
    mut spans: impl Iterator<Item = Span>,
    deps: &[Vec<usize>],
    kind: &str,
) -> Result<()> {
    // Iterative DFS keeps long acyclic chains off the native stack.
    let mut seen = vec![0u8; deps.len()];
    let mut stack = vec![];
    for root in 0..seen.len() {
        if seen[root] != 0 {
            continue;
        }
        stack.push((root, 0));
        while let Some((i, j)) = stack.pop() {
            let Some(&child) = deps[i].get(j) else {
                seen[i] = 2;
                continue;
            };
            seen[i] = 1;
            stack.push((i, j + 1));
            match seen[child] {
                0 => stack.push((child, 0)),
                1 => {
                    return Err(program.error(
                        id,
                        spans.nth(i).unwrap(),
                        &format!("recursive {kind} definitions are not allowed"),
                    ));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn resolve(
    program: &Program,
    id: usize,
    decls: &[Declarations],
    params: &[String],
    refs: &mut Vec<usize>,
    ty: &Type,
) -> Result<Ty> {
    let mut recurse = |t: &Type| resolve(program, id, decls, params, refs, t);
    match ty {
        Type::Array(elem) => recurse(elem).map(Ty::array),
        Type::Tuple(ts) => ts
            .iter()
            .map(recurse)
            .collect::<std::result::Result<_, _>>()
            .map(Tuple),
        Type::Named(ident, args) => {
            let s = &ident.text;
            let err = |message: String| program.error(id, ident.span, &message);
            if args.is_empty() {
                if let Some(i) = params.iter().position(|n| n == s) {
                    return Ok(Ty::Param(i));
                }
                if let Some(t) = Ty::named(s) {
                    return Ok(t);
                }
            }
            let actual = args
                .iter()
                .map(recurse)
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let module = &program.modules[id];
            let (target, name) = if let Some((prefix, name)) = s.split_once('.') {
                (
                    *module.imports.get(prefix).ok_or_else(|| {
                        err(format!("module {prefix} has not been imported"))
                            .with_kind(Issue::Module(prefix.into()))
                    })?,
                    name,
                )
            } else if let Some((target, name)) = module.items.get(s) {
                (*target, name.as_str())
            } else if !decls[id].types.contains_key(s)
                && let Some(&target) = module.imports.get("__prelude")
            {
                (target, s.as_str())
            } else {
                (id, s.as_str())
            };
            let i = *decls[target].types.get(name).ok_or_else(|| {
                err(format!("unknown type {s}")).with_kind(Issue::Type(s.clone()))
            })?;
            if target != id && name.starts_with('_') {
                return Err(err(format!("type {s} is private")));
            }
            let def = &program.modules[target].file.types[i];
            if args.len() != def.generics.len() {
                return Err(err(format!(
                    "type {s} expects {} type arguments",
                    def.generics.len()
                )));
            }
            if target == id {
                refs.push(i);
            }
            Ok(Ty::Named(target, name.to_owned(), actual))
        }
    }
}

pub(super) fn collect(program: &Program) -> Result<Vec<Declarations>> {
    let mut all: Vec<_> = program
        .modules
        .iter()
        .map(|_| Declarations::default())
        .collect();
    let mut exports = HashMap::new();
    for (id, m) in program.modules.iter().enumerate() {
        let mut aliases = HashSet::new();
        for import in &m.file.imports {
            let name = &import.alias;
            if let Some((owner, original)) = m.items.get(name) {
                let table = exports
                    .entry(*owner)
                    .or_insert_with(|| exported_names(&program.modules[*owner].file));
                match table.get(original.as_str()) {
                    Some(Export::Private) => {
                        return Err(program.error(
                            id,
                            import.name_span,
                            &format!("{original} is private"),
                        ));
                    }
                    None => {
                        return Err(program.error(
                            id,
                            import.name_span,
                            &format!(
                                "module {} does not export {original}",
                                loader::module_name(&import.path)
                            ),
                        ));
                    }
                    _ => {}
                }
            }
            if !aliases.insert(name)
                || name == "__prelude"
                || import.member.is_none() && builtins::module_exists(name)
                || Ty::named(name).is_some()
            {
                return Err(program
                    .error(
                        id,
                        import.alias_span,
                        &format!("name {name} is already in use, choose another name with 'as'"),
                    )
                    .with_kind(Issue::Duplicate));
            }
        }
        for (i, d) in m.file.types.iter().enumerate() {
            if aliases.contains(&d.name)
                || Ty::named(&d.name).is_some()
                || all[id].types.insert(d.name.clone(), i).is_some()
            {
                return Err(program
                    .error(id, d.span, &format!("name {} is already in use", d.name))
                    .with_kind(Issue::Duplicate));
            }
        }
    }
    for (id, m) in program.modules.iter().enumerate() {
        let mut functions = HashMap::new();
        let mut add = |span, name: &str, target, signature| {
            if m.imports.contains_key(name)
                || m.items.contains_key(name)
                || functions
                    .insert(name.to_owned(), (target, signature))
                    .is_some()
            {
                return Err(program
                    .error(id, span, &format!("name {name} is already in use"))
                    .with_kind(Issue::Duplicate));
            }
            Ok(())
        };
        let unique = |span, names: Vec<&str>, generic: bool| {
            let mut seen = HashSet::new();
            for n in names {
                if !seen.insert(n)
                    || generic
                        && (Ty::named(n).is_some()
                            || all[id].types.contains_key(n)
                            || m.items.contains_key(n))
                {
                    return Err(program
                        .error(id, span, &format!("name {n} is already in use"))
                        .with_kind(Issue::Duplicate));
                }
            }
            Ok(())
        };
        let mut graph = Vec::new();
        for d in &m.file.types {
            unique(
                d.span,
                d.generics.iter().map(String::as_str).collect(),
                true,
            )?;
            let result = Ty::Named(
                id,
                d.name.clone(),
                (0..d.generics.len()).map(Ty::Param).collect(),
            );
            let mut refs = vec![];
            let mut ty = |t: &Type| resolve(program, id, &all, &d.generics, &mut refs, t);
            let mut constructor = |name: &str, target, params: Vec<(String, Ty)>| {
                add(
                    d.span,
                    name,
                    target,
                    Signature {
                        required: params.len(),
                        params,
                        result: result.clone(),
                        generics: d.generics.len(),
                    },
                )
            };
            match &d.data {
                Data::Record(fields) => {
                    unique(
                        d.span,
                        fields.iter().map(|(n, _)| n.as_str()).collect(),
                        false,
                    )?;
                    let params = fields
                        .iter()
                        .map(|(name, t)| Ok((name.clone(), ty(t)?)))
                        .collect::<Result<_>>()?;
                    constructor(&d.name, Target::Record, params)?;
                }
                Data::Choice(choices) => {
                    for (name, payload) in choices {
                        let params = payload
                            .iter()
                            .enumerate()
                            .map(|(i, t)| Ok((i.to_string(), ty(t)?)))
                            .collect::<Result<_>>()?;
                        constructor(name, Target::Variant(name.clone()), params)?;
                    }
                }
            }
            graph.push(refs);
        }
        no_cycles(
            program,
            id,
            m.file.types.iter().map(|d| d.span),
            &graph,
            "type",
        )?;
        for (i, f) in m.file.functions.iter().enumerate() {
            unique(
                f.span,
                f.generics.iter().map(String::as_str).collect(),
                true,
            )?;
            unique(
                f.span,
                f.params.iter().map(|p| p.name.as_str()).collect(),
                false,
            )?;
            let ty = |t: &Type| resolve(program, id, &all, &f.generics, &mut Vec::new(), t);
            let sig = Signature {
                params: f
                    .params
                    .iter()
                    .map(|p| Ok((p.name.clone(), ty(&p.ty)?)))
                    .collect::<Result<_>>()?,
                required: f.params.iter().take_while(|p| p.default.is_none()).count(),
                result: ty(&f.result)?,
                generics: f.generics.len(),
            };
            add(f.span, &f.name, Target::Function(id, i), sig)?;
        }
        all[id].functions = functions;
    }
    Ok(all)
}
