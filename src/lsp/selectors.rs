//! Follow only the variables and functions used by the selected output group.
//! No evaluation, asset reads or expansion of loops during completion.
use crate::{
    ast::{Argument, Kind, Stmt},
    check::{self, Target},
    loader::Program,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Default)]
pub(super) struct Selectors {
    pub marks: BTreeMap<String, &'static str>,
    pub parts: BTreeSet<String>,
    pub inks: BTreeSet<String>,
}

pub(super) fn collect(program: &Program, group: &str) -> Selectors {
    let mut out = Selectors::default();
    let Some(entry) = &program.modules[0].file.entry else {
        return out;
    };
    let Some((_, emit)) = program
        .group_names()
        .zip(&entry.emits)
        .find(|(name, _)| *name == group)
    else {
        return out;
    };
    let Ok(checked) = check::checked(program, &HashMap::new()) else {
        return out;
    };
    let mut bindings: HashMap<_, _> = entry
        .bindings
        .iter()
        .filter_map(|s| match s {
            Stmt::Let(name, expr) => Some((name, expr)),
            _ => None,
        })
        .collect();
    let mut visited = HashSet::new();
    let mut pending = vec![(0, true, &emit.expr)];
    while let Some((id, top, expr)) = pending.pop() {
        let local = |e| (id, top, e);
        match &expr.kind {
            Kind::Name(n) if top => {
                if let Some(e) = bindings.remove(n) {
                    pending.push(local(e))
                }
            }
            Kind::Block(b) => {
                for stmt in &b.statements {
                    if let Stmt::Let(_, e) = stmt {
                        pending.push(local(e))
                    }
                }
                pending.push(local(&b.result));
            }
            Kind::If(_, yes, no) => pending.extend([local(yes), local(no)]),
            Kind::Match(value, arms) => {
                pending.push(local(value));
                pending.extend(arms.iter().map(|arm| local(&arm.body)));
            }
            Kind::For(p) => {
                pending.extend([local(&p.source), local(&p.body)]);
                if let Some((_, init)) = &p.state {
                    pending.push(local(init))
                }
            }
            Kind::Array(items) | Kind::Tuple(items) => pending.extend(items.iter().map(local)),
            Kind::Unary(_, e)
            | Kind::Member(e, _)
            | Kind::Parens(e)
            | Kind::Index(e, _)
            | Kind::Slice(e, _, _) => pending.push(local(e)),
            Kind::Binary(a, _, b) => pending.extend([local(a), local(b)]),
            Kind::Call(callee, args) => {
                pending.extend(args.iter().map(|a| local(&a.value)));
                let Some(call) = checked.calls.get(&(id, callee.span.start, callee.span.end))
                else {
                    continue;
                };
                let name = match &call.target {
                    Target::Builtin(f) => (f.module, f.name),
                    Target::Function(m, f) => {
                        let function = &program.modules[*m].file.functions[*f];
                        if program.modules[id].imports.get("__prelude") == Some(m) {
                            ("", function.name.as_str())
                        } else {
                            if visited.insert((*m, *f)) {
                                pending.push((*m, false, &function.body))
                            }
                            continue;
                        }
                    }
                    _ => continue,
                };
                out.observe(name, &call.keys, args);
            }
            _ => {}
        }
    }
    out
}

impl Selectors {
    fn observe(&mut self, name: (&str, &str), keys: &[String], args: &[Argument]) {
        let literal = |key: &str| {
            let i = keys.iter().position(|k| k == key)?;
            let Kind::String(text) = &args[i].value.kind else {
                return None;
            };
            (!text.is_empty()).then_some(text.as_str())
        };
        let mark = match name {
            ("", "instance") => {
                if let Some(key) = literal("key") {
                    self.parts.insert(key.to_owned());
                }
                None
            }
            ("", "spot") | ("color", "ink") => {
                if let Some(key) = literal("name") {
                    self.inks.insert(key.to_owned());
                }
                None
            }
            ("", "part") => Some(("cut", "path")),
            ("", "trace") => literal("kind").map(|n| (n, "path")),
            ("", "mask") => literal("kind").map(|n| (n, "mask")),
            ("tool", "trace") => literal("recipe").map(|n| (n, "path")),
            ("finish", "cover") => literal("recipe").map(|n| (n, "mask")),
            ("", "hinge") | ("paper", "join") | ("form", "cylinder") => {
                literal("mark").map(|n| (n, "path"))
            }
            ("", "crease" | "bifold") | ("paper", "bifold") => Some(("crease", "path")),
            ("finish", "varnish") => Some(("varnish", "mask")),
            ("finish", "ink") => Some(("ink", "mask")),
            ("code", "later") | ("", "coding") => Some(("qr", "frame")),
            _ => None,
        };
        if let Some((key, kind)) = mark {
            self.marks
                .entry(key.to_owned())
                .and_modify(|k| {
                    if *k != kind {
                        *k = "mark"
                    }
                })
                .or_insert(kind);
        }
    }
}
