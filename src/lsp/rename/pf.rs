use super::{Hit, Role};
use crate::ast::{Data, Span};
use crate::check;
use crate::loader::Program;
use crate::lsp::features;
use crate::syntax::lexer::{Tag, Token, lex};
use std::collections::{HashMap, HashSet};

// Go to the exported declaration even when a local alias has its own
// rename scope. A module name or path instead opens the module itself.
pub(super) fn import_definition(
    p: &Program,
    token: Token<'_>,
    hits: &[Hit],
) -> Option<(usize, Span)> {
    let m = &p.modules[0];
    let alias = hits
        .iter()
        .any(|h| h.span == token.span && h.symbol.role == Role::Alias);
    let in_path = |path: Span| path.start <= token.span.start && token.span.end <= path.end;
    let item = m.file.imports.iter().find(|item| {
        in_path(item.path_span)
            || item.name_span == token.span
            || (alias && token.text == item.alias)
    })?;
    let start = Span { start: 0, end: 0 };
    if let Some(&id) = m.imports.get(&item.alias) {
        return Some((id, start));
    }
    let (id, name) = m.items.get(&item.alias)?;
    if in_path(item.path_span) {
        return Some((*id, start));
    }
    Some((*id, features::export_span(p, *id, name)?))
}

// Resolve a single spelling. Never treat a receiver's property, a named
// argument, or a different module's export as a lexical use of the same word.
pub(super) fn find(p: &Program, name: &str) -> Vec<Hit> {
    let m = &p.modules[0];
    let Ok(words) = lex(&m.source) else {
        return Vec::new();
    };
    let owner = |i: usize| {
        let spelling = words[i].text;
        if i >= 2 && words[i - 1].text == "." {
            m.imports
                .get(words[i - 2].text)
                .copied()
                .filter(|&id| !p.modules[id].bundled)
                .map(|id| (id, spelling))
        } else if let Some((id, member)) = m.items.get(spelling) {
            Some((*id, member.as_str()))
        } else {
            Some((0, spelling))
        }
    };
    let file = &m.file;
    let mut decls = HashMap::new();
    let mut scopes = Vec::new();
    let mut types = HashMap::new();
    let mut aliases = HashSet::new();
    let mut labels = HashMap::new();
    let mut globals = HashMap::new();
    for (id, module) in p.modules.iter().enumerate().filter(|(_, m)| !m.bundled) {
        for f in &module.file.functions {
            if f.name == name {
                globals.insert(id, Role::Function);
                if id == 0 {
                    decls.insert(f.span.start, Role::Function);
                }
            }
            if f.params.iter().any(|p| p.name == name) {
                labels.insert((id, f.name.as_str()), Role::Parameter(f.name.clone()));
            }
        }
        for d in &module.file.types {
            if d.name == name {
                aliases.insert(id);
                globals.insert(id, Role::Type);
            }
            match &d.data {
                Data::Record(fields) => {
                    if fields.iter().any(|(n, _)| n == name) {
                        labels.insert((id, d.name.as_str()), Role::Field(d.name.clone()));
                    }
                }
                Data::Choice(variants) if variants.iter().any(|(n, _)| n == name) => {
                    globals.insert(id, Role::Variant);
                }
                _ => {}
            }
        }
    }
    let index = |byte| words.partition_point(|t| t.span.start < byte);
    let mut originals = HashMap::new();
    let mut member_alias = false;
    let mut implicit = None;
    for import in &file.imports {
        let explicit = import.alias_span != import.name_span;
        if let Some((id, member)) = m.items.get(&import.alias) {
            if member == name {
                originals.insert(import.name_span.start, *id);
            }
            if !explicit {
                continue;
            }
            member_alias |= import.alias == name;
        } else if !explicit && import.alias == name {
            implicit = Some(import.alias_span.start);
        }
        if import.alias == name {
            decls.insert(import.alias_span.start, Role::Alias);
        }
    }
    let imports_end = file.imports.last().map_or(0, |item| item.span.end);
    if let Some(entry) = &file.entry {
        for group in &entry.emits {
            if group.name.as_deref() == Some(name) {
                decls.insert(group.span.start, Role::Group);
            }
        }
    }
    for (t, scope, start) in features::bindings(&words, Some(p)) {
        if t.text != name {
            continue;
        }
        let role = if file.inputs.iter().any(|input| input.span.start == start) {
            Role::Input
        } else if let Some(f) = file.functions.iter().find(|f| f.span.start == start) {
            Role::Parameter(f.name.clone())
        } else {
            Role::Local(t.span.start)
        };
        decls.insert(t.span.start, role.clone());
        scopes.push((scope, role));
    }
    scopes.sort_unstable_by_key(|(s, _)| s.start);
    // Type contexts end at the body or a default expression. Type parameters
    // are local to the header, including generic records and choice payloads.
    let mut header = |span: Span, generics: &[String], record: Option<&str>| {
        let first = index(span.start);
        let mut generic = generics.iter().any(|n| n == name);
        for i in first + 1..index(span.end) {
            let t = words[i];
            if t.text != name {
                continue;
            }
            let pos = t.span.start;
            if record.is_some() && i == first + 1 {
                decls.insert(pos, Role::Type);
            } else if record.is_some() && matches!(words[i - 1].text, "=" | "|") {
                decls.insert(pos, Role::Variant);
            } else if let Some(record) = record
                && words[i + 1].text == ":"
            {
                decls.insert(pos, Role::Field(record.into()));
            } else if words[i + 1].text != ":" && words[i + 1].text != "." {
                if generic {
                    decls.insert(pos, Role::Generic(span.start));
                    generic = false;
                } else if generics.iter().any(|n| n == name) && words[i - 1].text != "." {
                    types.insert(pos, (0, Role::Generic(span.start)));
                } else if member_alias && words[i - 1].text != "." {
                    types.insert(pos, (0, Role::Alias));
                } else if let Some((id, _)) = owner(i).filter(|(id, _)| aliases.contains(id)) {
                    types.insert(pos, (id, Role::Type));
                }
            }
        }
    };
    for d in &file.types {
        header(d.span, &d.generics, Some(&d.name));
    }
    for f in &file.functions {
        header(
            Span {
                start: f.span.start,
                end: f.body.span.start,
            },
            &f.generics,
            None,
        );
    }
    for f in &file.functions {
        for expr in f.params.iter().filter_map(|p| p.default.as_ref()) {
            for t in &words[index(expr.span.start)..index(expr.span.end)] {
                types.remove(&t.span.start);
            }
        }
    }
    let fields = check::record_fields(p);
    let mut stack = Vec::<usize>::new();
    let mut hits = Vec::new();
    for (i, t) in words.iter().enumerate() {
        match t.text {
            "(" | "[" => stack.push(i),
            ")" | "]" => {
                stack.pop();
            }
            _ => {}
        }
        if t.tag != Tag::Name || t.text != name {
            continue;
        }
        let pos = t.span.start;
        let resolve = || {
            if let Some(role) = decls.get(&pos) {
                return Some((0, role.clone()));
            }
            // Only the original member belongs to the defining module.
            // Package paths and explicit local aliases are separate names.
            if pos < imports_end {
                let id = *originals.get(&pos)?;
                return Some((id, globals.get(&id)?.clone()));
            }
            if let Some(binding) = types.get(&pos) {
                return Some(binding.clone());
            }
            if words[i + 1].text == "=" {
                let callee = stack.last()?.checked_sub(1)?;
                let (id, original) = owner(callee)?;
                return Some((id, labels.get(&(id, original))?.clone()));
            }
            if words[i + 1].text == "."
                && m.imports.contains_key(name)
                && (i == 0 || words[i - 1].text != ".")
            {
                return Some((0, Role::Alias));
            }
            if let Some((id, _)) = fields.get(&pos)
                && words[i + 1].text != "."
            {
                if member_alias && m.items[name].0 == *id {
                    return Some((0, Role::Alias));
                }
                return Some((*id, Role::Variant));
            }
            if i > 0 && words[i - 1].text == "." {
                if let Some((id, record)) = fields.get(&t.span.end) {
                    return Some((*id, Role::Field(record.clone())));
                }
            } else if !matches!(words[i + 1].text, "(" | "=>") {
                let end = scopes.partition_point(|(s, _)| s.start <= pos);
                if let Some((scope, role)) = scopes[..end].last()
                    && pos <= scope.end
                {
                    return Some((0, role.clone()));
                }
            }
            if member_alias && (i == 0 || words[i - 1].text != ".") {
                return Some((0, Role::Alias));
            }
            let (id, _) = owner(i)?;
            globals.get(&id).cloned().map(|role| (id, role))
        };
        if let Some((id, role)) = resolve()
            && !p.modules[id].bundled
        {
            let mut hit = Hit::new(&p.modules[id].path, role, t.span, decls.contains_key(&pos));
            hit.implicit_module = implicit == Some(pos);
            hits.push(hit);
        }
    }
    hits
}
