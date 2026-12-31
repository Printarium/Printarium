use super::calls;
use super::workspace::{Workspace, range};
use crate::ast::{Data, Declaration, Expr, File, Kind, Span, Stmt};
use crate::check;
use crate::loader::{self, Program};
use crate::syntax::lexer::{KEYWORDS, Tag, Token, UNITS, layout, lex, marks};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Recover a view for editor queries only. All original token positions in a
/// candidate are preserved. Diagnostics always use the untouched buffer.
pub(super) fn partial(
    path: &Path,
    root: Option<&Path>,
    buffers: &HashMap<PathBuf, String>,
    source: &str,
    offset: usize,
) -> Option<Program> {
    let mut overlay = buffers.clone();
    let mut load = |candidate: String| {
        overlay.insert(path.to_owned(), candidate);
        loader::load_document(path, root, &overlay).ok()
    };
    let prefix = &source[..offset];
    // Complete the tail before dropping declarations. This keeps earlier
    // scopes alive even for hovers far above an unfinished last line.
    for text in std::iter::once(source).chain((offset < source.len()).then_some(prefix)) {
        let Ok(tokens) = lex(text) else { continue };
        let mut stack = Vec::new();
        let mut branches = Vec::new();
        for t in &tokens {
            match t.text {
                "(" => stack.push(')'),
                "[" => stack.push(']'),
                ")" | "]" => {
                    stack.pop();
                }
                "if" => branches.push(t.span.start),
                "else" => {
                    branches.pop();
                }
                _ => {}
            }
        }
        let mut close: String = stack.into_iter().rev().collect();
        // A suite may still be missing its else branch. Record the enclosing
        // line's indentation, including for 'value = if condition'.
        if branches.len() > usize::from(crate::syntax::NESTING_LIMIT) {
            continue;
        }
        let mut last_line = text.len();
        for start in branches.into_iter().rev() {
            if start >= last_line {
                continue;
            }
            let row = text[..start].rsplit('\n').next().unwrap();
            last_line = start - row.len();
            let pad = &row[..row.len() - row.trim_start_matches(' ').len()];
            close.push_str(&format!("\n{pad}else\n{pad}  _"));
        }
        let has_emit = tokens.iter().any(|t| t.text == "emit");
        for hole in ["", "_"] {
            let mut candidate = format!("{text}{hole}{close}");
            if !has_emit {
                candidate.push_str("\nemit []");
            }
            if candidate != source && crate::syntax::parse(&candidate).is_ok() {
                if let Some(program) = load(candidate) {
                    return Some(program);
                }
                break;
            }
        }
    }
    // Keep whole preceding declarations. Never resolve imports from a prefix
    // whose indentation or strings are still being edited.
    for (end, _) in prefix
        .rmatch_indices('\n')
        .filter(|(i, _)| !prefix[i + 1..].starts_with([' ', '\t']))
        .take(16)
    {
        let clean = &prefix[..end];
        for suffix in ["", "\nemit []"] {
            let candidate = format!("{clean}{suffix}");
            if crate::syntax::parse(&candidate).is_ok() {
                if let Some(program) = load(candidate) {
                    return Some(program);
                }
                break;
            }
        }
    }
    // Even the first incomplete line gets the real bundled prelude.
    load(String::new())
}

#[derive(Clone)]
struct Symbol {
    detail: String,
    kind: u8,
    definition: Option<(usize, Span)>,
}
type Symbols = BTreeMap<String, Symbol>;

fn symbols(
    program: Option<&Program>,
    locals: &[(Token<'_>, Span, usize)],
    at: usize,
    qualifier: &str,
    receiver_end: usize,
) -> Symbols {
    let mut items = Symbols::new();
    let imported = program
        .and_then(|p| p.modules[0].imports.get(qualifier))
        .copied();
    if imported.is_none() {
        for builtin in check::BUILTINS {
            let module = builtin.module;
            if qualifier.is_empty() && !module.is_empty() {
                items.entry(module.into()).or_insert_with(|| Symbol {
                    detail: format!("PF module {module}"),
                    kind: 9,
                    definition: None,
                });
            } else if qualifier == module {
                items.insert(
                    builtin.name.into(),
                    Symbol {
                        detail: builtin.label(),
                        kind: 3,
                        definition: None,
                    },
                );
            }
        }
    }
    if let Some(p) = program {
        if let Some(id) = imported {
            items.extend(exports(p, id));
        } else if qualifier.is_empty() {
            let m = &p.modules[0];
            if let Some(&id) = m.imports.get("__prelude") {
                items.extend(exports(p, id));
            }
            // Import just the selected declarations, keeping the definition
            // in the original file and the visible spelling at the call site.
            let mut tables = HashMap::new();
            for (alias, (id, original)) in &m.items {
                let table = tables.entry(*id).or_insert_with(|| exports(p, *id));
                if let Some(mut item) = table.get(original).cloned() {
                    if item.kind == 3 && original != alias {
                        item.detail.replace_range(..original.len(), alias);
                    }
                    items.insert(alias.clone(), item);
                }
            }
            items.extend(exports(p, 0));
            for import in &m.file.imports {
                let name = &import.alias;
                let Some(&id) = m.imports.get(name) else {
                    continue;
                };
                let path = &m.source[import.path_span.start..import.path_span.end];
                let mut detail = if m.source[import.span.start..].starts_with("from") {
                    let leaf = &m.source[import.name_span.start..import.name_span.end];
                    format!("from {path} import {leaf}")
                } else {
                    format!("import {path}")
                };
                if import.name_span != import.alias_span {
                    detail.push_str(&format!(" as {name}"));
                }
                items.insert(
                    name.clone(),
                    Symbol {
                        detail,
                        kind: 9,
                        definition: Some((id, Span { start: 0, end: 0 })),
                    },
                );
            }
        } else if items.is_empty() {
            for (name, detail) in check::field_entries(p, receiver_end) {
                items.insert(
                    name,
                    Symbol {
                        detail,
                        kind: 5,
                        definition: None,
                    },
                );
            }
        }
    }
    if qualifier.is_empty() {
        let mut types = None;
        for &(token, scope, site) in locals {
            if (scope.start..=scope.end).contains(&at)
                || (token.span.start..=token.span.end).contains(&at)
            {
                let name = token.text.to_owned();
                let binding_types = types
                    .get_or_insert_with(|| program.map(check::binding_types).unwrap_or_default());
                let detail = binding_types.remove(&(site, name.clone())).map_or_else(
                    || format!("local binding {name}"),
                    |ty| format!("{name}: {ty}"),
                );
                items.insert(
                    name,
                    Symbol {
                        detail,
                        kind: 6,
                        definition: Some((0, token.span)),
                    },
                );
            }
        }
        for &word in KEYWORDS {
            items.insert(
                word.into(),
                Symbol {
                    detail: format!("PF keyword {word}"),
                    kind: 14,
                    definition: None,
                },
            );
        }
    }
    items
}

fn exports(p: &Program, id: usize) -> Symbols {
    let m = &p.modules[id];
    declarations(&m.source, &m.file, Some(id))
}

fn type_detail(source: &str, d: &Declaration) -> (u8, String) {
    let kind = if matches!(d.data, Data::Record(_)) {
        22
    } else {
        13
    };
    (kind, source[d.span.start..d.span.end].to_owned())
}

pub(super) fn export_span(p: &Program, id: usize, name: &str) -> Option<Span> {
    exports(p, id).get(name)?.definition.map(|(_, span)| span)
}

/// Candidate modules in unfinished imports need not belong to a loaded graph.
/// Share visibility, declaration details and constructor discovery with dot access.
pub(super) fn import_members(source: &str, file: &File) -> Vec<Value> {
    declarations(source, file, None)
        .into_iter()
        .map(|(name, item)| json!({"label":name,"detail":item.detail,"kind":item.kind}))
        .collect()
}

fn declarations(source: &str, file: &File, id: Option<usize>) -> Symbols {
    let mut items = Symbols::new();
    let local = id == Some(0);
    for f in &file.functions {
        if !local && !f.public {
            continue;
        }
        let start = f.span.start;
        let detail = source[start..f.body.span.start]
            .trim_end()
            .trim_end_matches('=')
            .trim_end()
            .to_owned();
        items.insert(
            f.name.clone(),
            Symbol {
                detail,
                kind: 3,
                definition: id.map(|id| {
                    (
                        id,
                        Span {
                            start,
                            end: start + f.name.len(),
                        },
                    )
                }),
            },
        );
    }
    let Ok(tokens) = lex(source) else {
        return items;
    };
    for d in &file.types {
        if !local && d.name.starts_with('_') {
            continue;
        }
        let (kind, detail) = type_detail(source, d);
        let mut start = tokens.partition_point(|t| t.span.start < d.span.start);
        let mut add = |name: &str, kind| {
            if !local && name.starts_with('_') {
                return;
            }
            while let Some(t) = tokens.get(start) {
                if t.span.start >= d.span.end {
                    break;
                }
                start += 1;
                if t.text == name
                    && start >= 2
                    && matches!(tokens[start - 2].text, "type" | "=" | "|")
                {
                    items.insert(
                        name.to_owned(),
                        Symbol {
                            detail: detail.clone(),
                            kind,
                            definition: id.map(|id| (id, t.span)),
                        },
                    );
                    break;
                }
            }
        };
        add(&d.name, kind);
        if let Data::Choice(variants) = &d.data {
            for (name, _) in variants {
                add(name, 20);
            }
        }
    }
    items
}

// The parser owns scope boundaries. The token stream supplies the exact span
// of a declaration's identifier, including in a partially repaired document.
pub(super) fn bindings<'a>(
    tokens: &[Token<'a>],
    program: Option<&Program>,
) -> Vec<(Token<'a>, Span, usize)> {
    let Some(program) = program else {
        return vec![];
    };
    let file = &program.modules[0].file;
    let mut result = vec![];
    let mut stack = vec![];
    // The checker binds entry inputs only after checking every function.
    let declarations_end = file
        .functions
        .iter()
        .map(|f| f.span.end)
        .chain(file.types.iter().map(|d| d.span.end))
        .chain(file.inputs.iter().map(|i| i.span.end))
        .max()
        .unwrap_or(0);
    for input in &file.inputs {
        let i = tokens.partition_point(|t| t.span.start < input.span.start);
        if let Some(&name) = tokens.get(i + 1) {
            result.push((
                name,
                Span {
                    start: declarations_end + 1,
                    end: usize::MAX,
                },
                input.span.start,
            ));
        }
    }
    for f in &file.functions {
        for param in &f.params {
            let i = tokens.partition_point(|t| t.span.start < param.name_span.start);
            if let Some(&token) = tokens.get(i).filter(|t| t.span == param.name_span) {
                result.push((token, f.body.span, f.span.start));
            }
        }
        stack.push(&f.body);
    }
    if let Some(entry) = &file.entry {
        bind_statements(tokens, &entry.bindings, usize::MAX, &mut result, &mut stack);
        stack.extend(entry.emits.iter().map(|e| &e.expr));
    }
    while let Some(e) = stack.pop() {
        match &e.kind {
            Kind::Block(b) => {
                bind_statements(tokens, &b.statements, e.span.end, &mut result, &mut stack);
                stack.push(&b.result);
            }
            Kind::For(p) => {
                let start = tokens.partition_point(|t| t.span.start < e.span.start);
                let end = tokens.partition_point(|t| t.span.start < p.source.span.start);
                for w in tokens[start..end].windows(2) {
                    if matches!(w[0].text, "for" | "fold") && w[1].tag == Tag::Name {
                        result.push((w[1], p.body.span, e.span.start));
                    }
                }
                stack.push(&p.body);
            }
            Kind::If(_, yes, no) => {
                stack.push(yes);
                stack.push(no);
            }
            Kind::Match(_, arms) => {
                for arm in arms {
                    let first = tokens.partition_point(|t| t.span.start < arm.span.start);
                    let end = tokens.partition_point(|t| t.span.start < arm.body.span.start);
                    let params = tokens[first..end]
                        .iter()
                        .skip_while(|t| t.text != "(")
                        .filter(|t| t.tag == Tag::Name && t.text != "_");
                    result.extend(params.map(|&t| (t, arm.body.span, arm.span.start)));
                    stack.push(&arm.body);
                }
            }
            _ => (),
        }
    }
    result
}

fn bind_statements<'a, 'b>(
    tokens: &[Token<'a>],
    stmts: &'b [Stmt],
    end: usize,
    out: &mut Vec<(Token<'a>, Span, usize)>,
    stack: &mut Vec<&'b Expr>,
) {
    for stmt in stmts {
        if let Stmt::Let(name, expr) = stmt {
            let i = tokens.partition_point(|t| t.span.start < expr.span.start);
            if i >= 2 && tokens[i - 2].text == name && tokens[i - 1].text == "=" {
                out.push((
                    tokens[i - 2],
                    Span {
                        start: expr.span.end + 1,
                        end,
                    },
                    expr.span.start,
                ));
            }
            stack.push(expr);
        }
    }
}

fn group_name(tokens: &[Token<'_>], i: usize) -> bool {
    i > 0 && tokens[i - 1].text == "emit" && tokens.get(i + 1).is_some_and(|t| t.text == "=")
}

/// A partially typed numeric suffix intentionally fails the ordinary lexer.
/// Check the number before it and replace only the suffix, never its value.
pub(super) fn units(source: &str, at: usize, pm: bool) -> Option<Value> {
    let before = source[..at].trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let prefix = &source[before.len()..at];
    if prefix.is_empty()
        || !before.as_bytes().last().is_some_and(u8::is_ascii_digit)
        || !UNITS.iter().any(|u| u.starts_with(prefix))
    {
        return None;
    }
    let tokenize = if pm { marks } else { lex };
    let row = before.rsplit('\n').next()?;
    let tokens = tokenize(row).ok()?;
    let number = tokens.iter().rev().nth(1)?;
    if number.tag != Tag::Number || number.span.end != row.len() {
        return None;
    }
    let end = source.len()
        - source[at..]
            .trim_start_matches(|c: char| c.is_ascii_alphabetic())
            .len();
    let replace = range(
        source,
        Span {
            start: before.len(),
            end,
        },
    );
    let items = UNITS
        .iter()
        .filter(|u| {
            u.starts_with(prefix)
                && !(pm
                    && **u == "deg"
                    && tokens
                        .first()
                        .is_some_and(|t| matches!(t.text, "margin" | "bleed")))
        })
        .map(|u| {
            json!({"label":u,"kind":11,"detail":if *u == "deg" {"Angle"} else {"Length"},
            "textEdit":{"range":replace,"newText":u}})
        })
        .collect();
    Some(Value::Array(items))
}

/// The grammar allows a type after a colon, inside a nested type, and in
/// choice payloads. Use logical lines so multiline signatures work too.
fn type_context(line: &[Token<'_>]) -> bool {
    let mut depth = 0usize;
    let mut inside = false;
    let mut choice = false;
    let declaration = line.first().is_some_and(|t| t.text == "type");
    for t in line {
        match t.text {
            ":" => inside = true,
            "=" | "|" => {
                choice = declaration;
                inside = false;
            }
            "(" if choice => {
                inside = true;
                depth += 1;
            }
            "(" | "[" if inside => depth += 1,
            ")" | "]" if depth > 0 => depth -= 1,
            "," | ")" if depth == 0 => inside = false,
            _ => {}
        }
    }
    inside
}

fn types(line: &[Token<'_>], program: Option<&Program>, qualifier: &str) -> Vec<Value> {
    let input = line.first().is_some_and(|t| t.text == "input");
    let mut names = BTreeMap::new();
    if qualifier.is_empty() {
        for name in check::type_names(input) {
            names.insert(name, (25, format!("PF type {name}")));
        }
        // A generic header may not have a body yet, so the tokens are
        // authoritative for its type parameters.
        let start = 1 + usize::from(line.first().is_some_and(|t| t.text == "type"));
        if !input && line.get(start).is_some_and(|t| t.text == "[") {
            for t in line[start + 1..].iter().take_while(|t| t.text != "]") {
                if t.tag == Tag::Name {
                    names.insert(t.text, (25, format!("type parameter {}", t.text)));
                }
            }
        }
    }
    if !input && let Some(p) = program {
        let main = &p.modules[0];
        let module = if qualifier.is_empty() {
            for import in &main.file.imports {
                let name = &import.alias;
                if main.imports.contains_key(name) {
                    names.insert(name, (9, format!("PF module {name}")));
                } else if let Some((id, original)) = main.items.get(name) {
                    let m = &p.modules[*id];
                    if let Some(d) = m
                        .file
                        .types
                        .iter()
                        .find(|d| d.name == *original && !d.name.starts_with('_'))
                    {
                        names.insert(name, type_detail(&m.source, d));
                    }
                }
            }
            Some(main)
        } else {
            main.imports.get(qualifier).map(|&id| &p.modules[id])
        };
        if let Some(m) = module {
            for d in &m.file.types {
                if !qualifier.is_empty() && d.name.starts_with('_') {
                    continue;
                }
                names.insert(&d.name, type_detail(&m.source, d));
            }
        }
    }
    names
        .into_iter()
        .map(|(name, (kind, detail))| json!({"label":name, "kind":kind, "detail":detail}))
        .collect()
}

pub(super) fn completion_line(text: &str) -> Vec<Token<'_>> {
    let Ok(mut row) = layout(text) else {
        return Vec::new();
    };
    row.pop(); // EOF
    let closed = row
        .last()
        .is_some_and(|t| matches!(t.text, "<nl>" | "<dedent>"));
    while row.last().is_some_and(|t| t.span.start == t.span.end) {
        row.pop();
    }
    if closed
        && row
            .last()
            .is_some_and(|t| text[t.span.end..].contains('\n'))
    {
        return Vec::new();
    }
    let start = row
        .iter()
        .rposition(|t| matches!(t.text, "<nl>" | "<indent>" | "<dedent>"))
        .map_or(0, |i| i + 1);
    row.drain(..start);
    row
}

// Replace the entire identifier when editing in its middle, including the
// suffix after the caret. Leave normal end-of-word filtering to the client.
fn suggestions(mut items: Vec<Value>, source: &str, word: Option<&Token<'_>>, at: usize) -> Value {
    if let Some(token) = word.filter(|t| at < t.span.end) {
        let range = range(source, token.span);
        for item in &mut items {
            let text = item.get("insertText").unwrap_or(&item["label"]);
            item["textEdit"] = json!({"range":range,"newText":text});
        }
    }
    Value::Array(items)
}

pub(super) fn answer(
    ws: &Workspace,
    method: &str,
    source: &str,
    at: usize,
    program: Option<&Program>,
) -> Value {
    let mut repaired = String::new();
    let Ok(tokens) = lex(source).or_else(|_| {
        // A malformed token later in the buffer must not hide the name
        // under the cursor. Keep its whole suffix for mid-name queries.
        let suffix = source[at..]
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
            .count();
        lex(&source[..at + suffix]).or_else(|_| {
            repaired.push_str(&source[..at]);
            repaired.push('"');
            lex(&repaired)
        })
    }) else {
        return Value::Null;
    };
    let mut i = tokens.partition_point(|t| t.span.end < at);
    if let Some(next) = tokens.get(i + 1)
        && next.span.start == at
        && next.tag == Tag::Name
    {
        i += 1;
    }
    let Some(t) = tokens.get(i) else {
        return Value::Null;
    };
    if at < t.span.start || t.tag == Tag::Eof {
        let before = if i == 0 { 0 } else { tokens[i - 1].span.end };
        if source[before..at]
            .rsplit('\n')
            .next()
            .is_some_and(|s| s.contains("//"))
        {
            return Value::Null;
        }
    }
    if t.tag == Tag::String && t.span.start < at && at < t.span.end {
        return Value::Null;
    }
    let completion = method == "textDocument/completion";
    if !completion && let Some(value) = calls::label(ws, method, source, at, program) {
        return value;
    }
    let word = if t.span.start <= at
        && (t.tag == Tag::Name || (t.text == "fold" && i > 0 && tokens[i - 1].text == "."))
    {
        Some(t)
    } else {
        None
    };
    let prev = if word.is_none() && t.span.end == at && t.text == "." {
        i + 1
    } else {
        i
    };
    // In an import declaration the leaf and the optional "as" alias refer
    // to a single binding. Dots there are path separators, not member access.
    let mut imported_name = None;
    if !completion && let (Some(p), Some(token)) = (program, word) {
        let m = &p.modules[0];
        for import in &m.file.imports {
            if token.span == import.alias_span || token.span == import.name_span {
                imported_name = Some(import.alias.as_str());
                break;
            }
            if token.span.start >= import.path_span.start && token.span.end <= import.path_span.end
            {
                let text = &m.source[import.path_span.start..import.path_span.end];
                if method == "textDocument/hover" {
                    return json!({"contents":{"kind":"plaintext","value":format!("PF module {text}")},
                        "range":range(source,import.path_span)});
                }
                if method == "textDocument/definition" {
                    let id = m
                        .imports
                        .get(&import.alias)
                        .or_else(|| m.items.get(&import.alias).map(|(id, _)| id));
                    if let Some(module) = id.map(|&id| &p.modules[id])
                        && !module.bundled
                        && let Some(uri) = ws.uri(&p.root, &module.path)
                    {
                        return json!({"uri":uri, "range":range("",Span{start:0,end:0})});
                    }
                }
                return Value::Null;
            }
        }
    }
    let (qualifier, receiver_end) =
        if imported_name.is_none() && prev >= 2 && tokens[prev - 1].text == "." {
            let receiver = tokens[prev - 2];
            (receiver.text, receiver.span.end)
        } else {
            ("", 0)
        };
    let line = if completion {
        let line = completion_line(&source[..word.map_or(at, |t| t.span.start)]);
        if type_context(&line) {
            return suggestions(types(&line, program, qualifier), source, word, at);
        }
        if line.first().is_some_and(|t| t.text == "input")
            && line.get(4).is_some_and(|t| t.text == "=")
        {
            let values = if line[3].text == "Bool" {
                vec![
                    json!({"label":"true","kind":12}),
                    json!({"label":"false","kind":12}),
                ]
            } else {
                vec![]
            };
            return suggestions(values, source, word, at);
        }
        line
    } else {
        Vec::new()
    };
    // A synthetic suffix must never introduce a local in the actual document.
    let parsed;
    let locals = if qualifier.is_empty() {
        let raw = if let Some(p) = program
            && p.modules[0].source != source
        {
            parsed = lex(&p.modules[0].source).unwrap_or_default();
            &parsed
        } else {
            &tokens
        };
        let mut locals = bindings(raw, program);
        locals.retain(|(t, _, _)| source.get(t.span.start..t.span.end) == Some(t.text));
        locals
    } else {
        Vec::new()
    };
    let group = group_name(&tokens, i);
    let items = if group {
        Symbols::from([(
            t.text.into(),
            Symbol {
                detail: format!("output group {}", t.text),
                kind: 17,
                definition: Some((0, t.span)),
            },
        )])
    } else {
        symbols(program, &locals, at, qualifier, receiver_end)
    };
    if completion {
        let expr = line
            .iter()
            .any(|t| matches!(t.text, "=" | "emit" | "require" | "=>"));
        let mut results = items
            .into_iter()
            .filter(|(name, symbol)| {
                !(expr
                    && symbol.kind == 14
                    && matches!(
                        name.as_str(),
                        "input" | "emit" | "import" | "from" | "as" | "type" | "require"
                    ))
            })
            .map(|(name, symbol)| json!({"label":name,"detail":symbol.detail,"kind":symbol.kind}))
            .collect();
        calls::complete(source, at, program, ws.snippets, &mut results);
        return suggestions(results, source, word, at);
    }
    let Some(token) = word else {
        return Value::Null;
    };
    if method == "textDocument/hover" && qualifier.is_empty() && check::is_type(token.text) {
        return json!({"contents":{"kind":"plaintext","value":format!("PF type {}", token.text)},"range":range(source,token.span)});
    }
    let name = imported_name.unwrap_or(token.text);
    let Some(symbol) = items.get(name) else {
        return Value::Null;
    };
    if method == "textDocument/hover" {
        if symbol.kind == 3
            && let Some(notes) = calls::hover(program, qualifier, name)
        {
            return json!({"contents":notes.hover(&symbol.detail,ws.markdown),"range":range(source,token.span)});
        }
        return json!({"contents":{"kind":"plaintext","value":symbol.detail},"range":range(source,token.span)});
    }
    let (Some((id, span)), Some(program)) = (symbol.definition, program) else {
        return Value::Null;
    };
    let target = &program.modules[id];
    if method == "textDocument/references" {
        let Some(uri) = ws.uri(&program.root, &program.modules[0].path) else {
            return json!([]);
        };
        // PF disallows shadowing. Exclude labels, unrelated modules and adjacent scopes.
        let mut result = Vec::new();
        let scope = locals
            .iter()
            .find(|(n, _, _)| n.span == span)
            .map(|(_, range, _)| *range);
        for (i, t) in tokens.iter().enumerate() {
            if t.text != token.text
                || group_name(&tokens, i) != group
                || (t.span != span
                    && tokens
                        .get(i + 1)
                        .is_some_and(|next| matches!(next.text, ":" | "=")))
            {
                continue;
            }
            let module = if i >= 2 && tokens[i - 1].text == "." {
                tokens[i - 2].text
            } else {
                ""
            };
            if module == qualifier
                && (t.span == span
                    || scope.is_none_or(|r| (r.start..=r.end).contains(&t.span.start)))
            {
                result.push(json!({"uri":uri, "range":range(source,t.span)}));
            }
        }
        return Value::Array(result);
    }
    if target.bundled {
        return Value::Null;
    }
    let Some(uri) = ws.uri(&program.root, &target.path) else {
        return Value::Null;
    };
    json!({"uri":uri,"range":range(&target.source,span)})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_an_entry_keeps_complete_functions_visible() {
        let dir = tempfile::tempdir().unwrap();
        let source = "size(): Int = 1\nx = size()\ny = \"";
        let at = source.rfind("size").unwrap() + 2;
        let path = dir.path().join("box.pf");
        let mut ws = Workspace::default();
        let uri = url::Url::from_file_path(&path).unwrap();
        ws.update(
            "textDocument/didOpen",
            &json!({
                "textDocument":{"uri":uri.as_str(),"version":1,"text":source}
            }),
        )
        .unwrap();
        let p = partial(&path, None, &HashMap::new(), source, at).unwrap();
        let query = |method| answer(&ws, method, source, at, Some(&p));
        let items = query("textDocument/completion");
        assert!(
            items
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["label"] == "size")
        );
        assert_eq!(
            query("textDocument/hover")["contents"]["value"],
            "size(): Int"
        );
        assert_eq!(
            query("textDocument/definition")["range"]["start"]["line"],
            0
        );
        let prefix = &source[..at];
        let items = answer(&ws, "textDocument/completion", prefix, at, Some(&p));
        assert!(
            items
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["label"] == "size")
        );
    }

    #[test]
    fn completion_works_without_an_entry() {
        let source = "x = draw.";
        let items = answer(
            &Workspace::default(),
            "textDocument/completion",
            source,
            source.len(),
            None,
        );
        let items = items.as_array().unwrap();
        for name in ["line", "bleed"] {
            assert!(items.iter().any(|v| v["label"] == name));
        }
    }
}
