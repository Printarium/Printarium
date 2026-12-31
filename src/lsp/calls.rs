//! Call-site information for incomplete PF expressions. Layout supplies implicit
//! commas, even when the enclosing function or entry cannot yet be parsed.
use super::workspace::{Workspace, range};
use crate::ast::{Data, Span, Type};
use crate::check;
use crate::loader::{Module, Program};
use crate::syntax::lexer::{Tag, Token, layout, lex};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

#[derive(Clone)]
struct Parameter<'a> {
    name: &'a str,
    name_span: Option<Span>,
    label: String,
    required: bool,
}

#[derive(Clone)]
struct Signature<'a> {
    params: Vec<Parameter<'a>>,
    result: String,
    generics: String,
    decl: Option<(&'a Module, Span, &'a str)>,
    bare: bool,
}

impl Signature<'_> {
    fn notes(&self, module: &str, name: &str) -> Option<super::help::Notes> {
        super::help::notes(
            module,
            name,
            self.decl,
            self.params.iter().filter(|p| p.required).map(|p| p.name),
        )
    }
}

pub(super) fn hover(
    program: Option<&Program>,
    module: &str,
    name: &str,
) -> Option<super::help::Notes> {
    declarations(program, module, Some(name))
        .remove(name)
        .or_else(|| builtin(module, name))?
        .notes(module, name)
}

fn builtin(module: &str, name: &str) -> Option<Signature<'static>> {
    let function = check::builtin(module, name)?;
    Some(Signature {
        params: function
            .parameters()
            .map(|(name, label, required)| Parameter {
                name,
                name_span: None,
                label,
                required,
            })
            .collect(),
        result: function.result.to_owned(),
        generics: String::new(),
        decl: None,
        bare: false,
    })
}

fn ty(t: &Type) -> String {
    let list = |items: &[Type]| items.iter().map(ty).collect::<Vec<_>>().join(", ");
    match t {
        Type::Array(item) => format!("[{}]", ty(item)),
        Type::Tuple(items) => format!("({})", list(items)),
        Type::Named(name, args) if !args.is_empty() => format!("{}[{}]", name.text, list(args)),
        Type::Named(name, _) => name.text.clone(),
    }
}

fn generic(names: &[String]) -> String {
    if names.is_empty() {
        String::new()
    } else {
        format!("[{}]", names.join(", "))
    }
}

// Use the declaration AST even if the body (or another module) has type errors.
// Local definitions take precedence over the automatic prelude.
fn declarations<'a>(
    program: Option<&'a Program>,
    module: &str,
    wanted: Option<&str>,
) -> HashMap<&'a str, Signature<'a>> {
    let mut items = HashMap::new();
    let Some(p) = program else { return items };
    let main = &p.modules[0];
    if !module.is_empty() {
        if let Some(&id) = main.imports.get(module) {
            collect(&p.modules[id], false, wanted, &mut items);
        }
        return items;
    }
    if let Some(&id) = main.imports.get("__prelude") {
        collect(&p.modules[id], false, wanted, &mut items);
    }
    let mut tables = HashMap::new();
    for (alias, (id, member)) in &main.items {
        if wanted.is_some_and(|name| name != alias) {
            continue;
        }
        let table = tables.entry(*id).or_insert_with(|| {
            let mut table = HashMap::new();
            collect(
                &p.modules[*id],
                false,
                wanted.map(|_| member.as_str()),
                &mut table,
            );
            table
        });
        if let Some(sig) = table.get(member.as_str()) {
            items.insert(alias.as_str(), sig.clone());
        }
    }
    collect(main, true, wanted, &mut items);
    items
}

fn collect<'a>(
    m: &'a Module,
    local: bool,
    wanted: Option<&str>,
    items: &mut HashMap<&'a str, Signature<'a>>,
) {
    let visible = |name: &str| local || !name.starts_with('_');
    let include = |name: &str| visible(name) && wanted.is_none_or(|w| w == name);
    for f in &m.file.functions {
        if !include(&f.name) {
            continue;
        }
        let params = f
            .params
            .iter()
            .map(|param| {
                let mut label = format!("{}: {}", param.name, ty(&param.ty));
                if let Some(expr) = &param.default {
                    label.push_str(" = ");
                    label.push_str(&m.source[expr.span.start..expr.span.end]);
                }
                Parameter {
                    name: &param.name,
                    name_span: Some(param.name_span),
                    label,
                    required: param.default.is_none(),
                }
            })
            .collect();
        items.insert(
            f.name.as_str(),
            Signature {
                params,
                result: ty(&f.result),
                generics: generic(&f.generics),
                decl: Some((
                    m,
                    Span {
                        start: f.span.start,
                        end: f.body.span.start,
                    },
                    &f.name,
                )),
                bare: false,
            },
        );
    }
    for d in &m.file.types {
        if !visible(&d.name) {
            continue;
        }
        let result = || format!("{}{}", d.name, generic(&d.generics));
        match &d.data {
            Data::Record(fields) if include(&d.name) => {
                let params = fields
                    .iter()
                    .map(|(name, t)| Parameter {
                        name,
                        name_span: None,
                        label: format!("{name}: {}", ty(t)),
                        required: true,
                    })
                    .collect();
                items.insert(
                    d.name.as_str(),
                    Signature {
                        params,
                        result: result(),
                        generics: generic(&d.generics),
                        decl: Some((m, d.span, &d.name)),
                        bare: false,
                    },
                );
            }
            Data::Choice(variants) => {
                for (name, payload) in variants {
                    if !include(name) {
                        continue;
                    }
                    let params = payload
                        .iter()
                        .map(|t| Parameter {
                            name: "",
                            name_span: None,
                            label: ty(t),
                            required: true,
                        })
                        .collect();
                    items.insert(
                        name.as_str(),
                        Signature {
                            params,
                            result: result(),
                            generics: String::new(),
                            decl: None,
                            bare: payload.is_empty(),
                        },
                    );
                }
            }
            _ => {}
        }
    }
}

struct Call<'a> {
    module: &'a str,
    name: &'a str,
    args: Vec<&'a [Token<'a>]>,
    active: usize,
}

// A blank argument line before ')' has no token yet. Let the compiler's layout
// rules decide whether this line begins a new argument or continues the last.
fn editing(source: &str, at: usize) -> Cow<'_, str> {
    if source[..at]
        .rsplit_once('\n')
        .is_some_and(|(_, pad)| pad.trim().is_empty())
        && matches!(source[at..].trim_start().chars().next(), None | Some(')'))
    {
        let mut repaired = source.to_owned();
        repaired.insert(at, '_');
        Cow::Owned(repaired)
    } else {
        Cow::Borrowed(source)
    }
}

fn named<'a>(arg: &[Token<'a>]) -> Option<Token<'a>> {
    let first = *arg.first()?;
    (first.tag == Tag::Name && arg.get(1)?.text == "=").then_some(first)
}

impl<'a> Call<'a> {
    fn find(tokens: &'a [Token<'a>], source: &str, at: usize) -> Option<Self> {
        let end = tokens.partition_point(|t| t.span.end <= at);
        let gap = tokens[..end]
            .iter()
            .rev()
            .find(|t| t.span.start < t.span.end)
            .map_or(0, |t| t.span.end);
        if source[gap..at].rsplit('\n').next()?.contains("//")
            && tokens
                .get(end)
                .is_none_or(|t| t.tag != Tag::String || t.span.start >= at)
        {
            return None;
        }
        let mut depth = 0usize;
        // Skip completed nested expressions and stop at the innermost direct call.
        let open = (1..end).rev().find(|&i| {
            match tokens[i].text {
                ")" | "]" => depth += 1,
                "(" | "[" if depth > 0 => depth -= 1,
                "(" if tokens[i - 1].tag == Tag::Name || tokens[i - 1].text == "fold" => {
                    return true;
                }
                _ => {}
            }
            false
        })?;
        if tokens[..open]
            .iter()
            .rev()
            .take_while(|t| t.text != "<nl>")
            .any(|t| t.text == "type")
            || tokens.get(open + 2).is_some_and(|t| t.text == ":")
        {
            return None;
        }
        let name = tokens[open - 1].text;
        let module = if open >= 3 && tokens[open - 2].text == "." {
            tokens[open - 3].text
        } else {
            ""
        };
        let mut args = Vec::new();
        let mut active = 0;
        let mut start = open + 1;
        for (i, t) in tokens.iter().enumerate().skip(start) {
            match t.text {
                "(" | "[" => depth += 1,
                ")" | "]" if depth > 0 => depth -= 1,
                "," if depth == 0 => {
                    args.push(&tokens[start..i]);
                    if t.span.end <= at
                        && (t.span.start != t.span.end || source[t.span.end..at].contains('\n'))
                    {
                        active = args.len();
                    }
                    start = i + 1;
                }
                ")" | "]" | "" => {
                    if tokens
                        .get(i + 1)
                        .is_some_and(|next| matches!(next.text, ":" | "=>"))
                    {
                        return None;
                    }
                    args.push(&tokens[start..i]);
                    break;
                }
                _ => {}
            }
        }
        if args.len() <= active {
            return None;
        }
        Some(Self {
            module,
            name,
            args,
            active,
        })
    }

    fn signature<'p>(&self, program: Option<&'p Program>) -> Option<Signature<'p>> {
        declarations(program, self.module, Some(self.name))
            .remove(self.name)
            .or_else(|| builtin(self.module, self.name))
    }

    // Ignore the current slot, including an existing label being replaced.
    // Once a named argument precedes it, positional arguments are illegal.
    fn supplied<'s>(&'s self, sig: &'s Signature<'_>) -> (HashSet<&'s str>, bool) {
        let mut used = HashSet::new();
        let mut named_only = named(self.args[self.active]).is_some();
        for (i, arg) in self.args.iter().enumerate() {
            if i == self.active {
                continue;
            }
            if let Some(t) = named(arg) {
                named_only |= i < self.active;
                used.insert(t.text);
            } else if !arg.is_empty()
                && let Some(p) = sig.params.get(i)
            {
                used.insert(p.name);
            }
        }
        (used, named_only)
    }
}

pub(super) fn signature_help(source: &str, at: usize, program: Option<&Program>) -> Value {
    let source = editing(source, at);
    let Ok(tokens) = layout(&source).or_else(|_| layout(&source[..at])) else {
        return Value::Null;
    };
    let Some(call) = Call::find(&tokens, &source, at) else {
        return Value::Null;
    };
    let Some(sig) = call.signature(program) else {
        return Value::Null;
    };
    let prefix = if call.module.is_empty() {
        String::new()
    } else {
        format!("{}.", call.module)
    };
    let parameters: Vec<_> = sig
        .params
        .iter()
        .map(|p| json!({"label":p.label}))
        .collect();
    let labels = sig
        .params
        .iter()
        .map(|p| p.label.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let label = format!(
        "{prefix}{}{}({labels}): {}",
        call.name, sig.generics, sig.result
    );
    let active = named(call.args[call.active])
        .and_then(|t| sig.params.iter().position(|p| p.name == t.text))
        .or_else(|| {
            let (used, named_only) = call.supplied(&sig);
            if named_only {
                sig.params.iter().position(|p| !used.contains(p.name))
            } else {
                None
            }
        })
        .unwrap_or(call.active)
        .min(parameters.len().saturating_sub(1));
    let mut result = json!({"signatures":[{"label":label,"parameters":parameters}],"activeSignature":0,"activeParameter":active});
    if let Some(notes) = sig.notes(call.module, call.name) {
        result["signatures"][0]["documentation"] =
            json!({"kind":"plaintext","value":notes.plain()});
    }
    result
}

pub(super) fn label(
    ws: &Workspace,
    method: &str,
    source: &str,
    at: usize,
    program: Option<&Program>,
) -> Option<Value> {
    if !source[at..]
        .trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
        .trim_start()
        .starts_with('=')
    {
        return None;
    }
    let tokens = layout(source).or_else(|_| layout(&source[..at])).ok()?;
    let call = Call::find(&tokens, source, at)?;
    let token = named(call.args[call.active])?;
    if !(token.span.start..=token.span.end).contains(&at) {
        return None;
    }
    // Never resolve the label as a same-named local variable.
    let resolve = || {
        let sig = call.signature(program)?;
        let param = sig.params.iter().find(|p| p.name == token.text)?;
        if method == "textDocument/hover" {
            return Some(
                json!({"contents":{"kind":"plaintext","value":param.label},"range":range(source,token.span)}),
            );
        }
        if method != "textDocument/definition" {
            return None;
        }
        let (m, span, _) = sig.decl?;
        if m.bundled {
            return None;
        }
        let span = param.name_span.or_else(|| {
            // Record constructors use the field declaration as the label target.
            let tokens = lex(&m.source[span.start..span.end]).ok()?;
            let target = tokens
                .windows(2)
                .find(|w| w[0].text == param.name && w[1].text == ":")?[0]
                .span;
            Some(Span {
                start: span.start + target.start,
                end: span.start + target.end,
            })
        })?;
        let uri = ws.uri(&program?.root, &m.path)?;
        Some(json!({"uri":uri,"range":range(&m.source,span)}))
    };
    Some(resolve().unwrap_or(Value::Null))
}

pub(super) fn complete(
    source: &str,
    at: usize,
    program: Option<&Program>,
    snippets: bool,
    items: &mut Vec<Value>,
) {
    let source = editing(source, at);
    let Ok(tokens) = layout(&source).or_else(|_| layout(&source[..at])) else {
        return;
    };
    let start = source[..at]
        .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
        .len();
    let prefix = &source[start..at];
    let i = tokens.partition_point(|t| t.span.start < start);
    let module = if i >= 2 && tokens[i - 1].text == "." {
        tokens[i - 2].text
    } else {
        ""
    };
    let after = source[at..]
        .trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
        .trim_start();
    {
        let mut index = declarations(program, module, None);
        for item in items.iter_mut() {
            if !matches!(item["kind"].as_u64(), Some(3 | 20 | 22)) {
                continue;
            }
            let Some(name) = item["label"].as_str().map(str::to_owned) else {
                continue;
            };
            let Some(sig) = index
                .remove(name.as_str())
                .or_else(|| builtin(module, &name))
            else {
                continue;
            };
            if item["kind"] == 3
                && let Some(notes) = sig.notes(module, &name)
            {
                item["documentation"] = json!({"kind":"plaintext","value":notes.plain()});
            }
            if sig.bare || !snippets || after.starts_with('(') {
                continue;
            }
            let args = sig
                .params
                .iter()
                .filter(|p| p.required)
                .enumerate()
                .map(|(i, p)| {
                    let hint = if p.name.is_empty() { "value" } else { p.name };
                    format!("${{{}:{hint}}}", i + 1)
                })
                .collect::<Vec<_>>()
                .join(", ");
            item["insertText"] = format!("{name}({args})$0").into();
            item["insertTextFormat"] = json!(2);
        }
    }
    if !module.is_empty() {
        return;
    }
    let Some(call) = Call::find(&tokens, &source, at) else {
        return;
    };
    let current = call.args[call.active];
    if current.first().is_some_and(|t| t.span.start < start) {
        return;
    }
    let Some(sig) = call.signature(program) else {
        return;
    };
    let (used, named_only) = call.supplied(&sig);
    if named_only {
        items.clear()
    }
    let mut labels = Vec::new();
    for (i, p) in sig.params.iter().enumerate() {
        if p.name.is_empty() || used.contains(p.name) || !p.name.starts_with(prefix) {
            continue;
        }
        let insert = if named(current).is_some() {
            p.name.to_owned()
        } else {
            format!("{} = ", p.name)
        };
        labels.push(json!({"label":p.name, "kind":5, "detail":p.label,
            "insertText":insert, "sortText":format!("0{i:05}"),"preselect":!prefix.is_empty() && labels.is_empty()}));
    }
    items.splice(..0, labels);
}
