//! Static PF checks. This pass never evaluates a function or opens artwork.
mod builtins;
mod editor;
mod symbols;
mod types;
pub(crate) use builtins::{BUILTINS, lookup as builtin};
use editor::EditorQuery;
pub(crate) use editor::editor_diagnostics;
pub(crate) use editor::{binding_types, field_entries, is_type, record_fields, type_names};
use symbols::{BoundCall, Declarations};
pub(crate) use symbols::{Calls, Export, Target, exported_names};

use crate::ast::{Arm, Data, Expr, Kind, Span, Stmt};
use crate::diagnostic::{Diagnostic, DiagnosticKind as Issue};
use crate::loader::{self, Program};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use types::Ty::{self, Array, Atom, Tuple};

type Result<T> = std::result::Result<T, Diagnostic>;

struct Signature {
    generics: usize,
    params: Vec<(String, Ty)>,
    required: usize,
    result: Ty,
}

pub fn check(program: &Program) -> Result<()> {
    with_bindings(program, &HashMap::new())
}

pub fn with_bindings(program: &Program, bindings: &HashMap<String, String>) -> Result<()> {
    checked(program, bindings).map(drop)
}

pub(crate) struct Checked {
    pub calls: Calls,
    pub inputs: Vec<PathBuf>,
    pub params: Vec<(String, Expr)>,
}

/// Return all statically declared input paths, including unused functions' resources.
pub(crate) fn checked(program: &Program, bindings: &HashMap<String, String>) -> Result<Checked> {
    analyze(program, bindings, &mut EditorQuery::default())
}

pub(crate) fn fields(owner: &str) -> impl Iterator<Item = (&'static str, &'static str)> {
    const ALL: &[&str] = &["Graphic", "Blank", "Part"];
    const TABLE: &[(&[&str], &str, &str)] = &[
        (&["Point"], "x", "Length"),
        (&["Point"], "y", "Length"),
        (&["Size"], "w", "Length"),
        (&["Size"], "h", "Length"),
        (ALL, "width", "Length"),
        (ALL, "height", "Length"),
        (ALL, "size", "Size"),
        (&["Blank", "Part"], "thickness", "Length"),
        (&["Blank"], "region", "Region"),
        (&["Graphic"], "layer", "Layer"),
        (&["Graphic"], "trim", "(Point, Point)"),
        (&["Graphic"], "bounds", "(Point, Point)"),
        (&["Graphic"], "bleed", "(Point, Point)"),
        (&["Graphic"], "has_ink", "Bool"),
        (&["Graphic"], "ink_min", "Point"),
        (&["Graphic"], "ink_max", "Point"),
        (&["Graphic"], "has_baseline", "Bool"),
        (&["Graphic"], "baseline", "Length"),
    ];
    TABLE
        .iter()
        .filter_map(move |&(types, name, ty)| types.contains(&owner).then_some((name, ty)))
}

fn analyze(
    program: &Program,
    bindings: &HashMap<String, String>,
    query: &mut EditorQuery,
) -> Result<Checked> {
    let declarations = symbols::collect(program)?;
    let mut inputs = loader::PathSet::default();
    let mut params = vec![];
    let mut calls = Calls::new();
    for (id, m) in program.modules.iter().enumerate() {
        if !m.bundled {
            inputs
                .record(&m.path)
                .map_err(|e| program.error(id, Span { start: 0, end: 0 }, &e))?;
        }
        let mut deps = vec![];
        let mut checker = Checker {
            program,
            id,
            declarations: &declarations,
            inputs: &mut inputs,
            query,
            budget: 1_000_000,
            locals: HashMap::new(),
            calls: &mut calls,
            dependencies: vec![],
        };
        for f in &m.file.functions {
            let (_, sig) = &declarations[id].functions[&f.name];
            for (param, (_, ty)) in f.params.iter().zip(&sig.params) {
                if let Some(default) = &param.default {
                    checker.expect(default, ty)?;
                }
            }
            for (name, ty) in &sig.params {
                checker.bind(name, ty.clone(), f.span)?;
            }
            if let Err(error) = checker.expect(&f.body, &sig.result) {
                checker.recover(error)?;
            }
            checker.locals.clear();
            deps.push(std::mem::take(&mut checker.dependencies));
        }
        symbols::no_cycles(
            program,
            id,
            m.file.functions.iter().map(|f| f.span),
            &deps,
            "function",
        )?;
        if let Some(entry) = &m.file.entry {
            for input in &m.file.inputs {
                let ty = Ty::named(&input.ty.text).filter(Ty::input).ok_or_else(|| {
                    checker
                        .error(input.ty.span, "expected a scalar input type")
                        .with_kind(Issue::ScalarInput)
                })?;
                if let Err(error) = checker.expect(&input.default, &ty) {
                    checker.recover(error)?;
                }
                let mut value = input.default.clone();
                if let Some(raw) = bindings.get(&input.name) {
                    value.kind = crate::syntax::literal(raw)
                        .map_err(|e| checker.error(input.span, &e.message))?;
                    checker.expect(&value, &ty)?;
                }
                checker.bind(&input.name, ty, input.span)?;
                params.push((input.name.clone(), value));
            }
            if let Some(key) = bindings
                .keys()
                .filter(|k| !checker.locals.contains_key(*k))
                .min()
            {
                return Err(checker.error(
                    entry.emits[0].expr.span,
                    &format!("unknown entry input {key}"),
                ));
            }
            checker.entry_statements(&entry.bindings)?;
            let mut names = HashSet::new();
            for emit in &entry.emits {
                if let Some(name) = &emit.name
                    && !names.insert(name)
                {
                    return Err(checker.error(emit.span, &format!("duplicate output group {name}")));
                }
                let ty = checker.expr(&emit.expr)?;
                if !matches!(&ty, Array(inner) if matches!(**inner, Atom("Part" | "Graphic") | Ty::Hole))
                {
                    return Err(checker.error(
                        emit.expr.span,
                        &format!("expected [Part] or [Graphic], found {ty}"),
                    ));
                }
            }
        }
    }
    let mut paths: Vec<_> = inputs
        .paths
        .into_iter()
        .map(|p| program.root.join(p))
        .collect();
    paths.sort();
    Ok(Checked {
        inputs: paths,
        calls,
        params,
    })
}

struct Checker<'a> {
    program: &'a Program,
    id: usize,
    declarations: &'a [Declarations],
    inputs: &'a mut loader::PathSet,
    query: &'a mut EditorQuery,
    budget: usize,
    locals: HashMap<String, Ty>,
    calls: &'a mut Calls,
    dependencies: Vec<usize>,
}

impl Checker<'_> {
    fn error(&self, span: Span, message: &str) -> Diagnostic {
        self.program.error(self.id, span, message)
    }

    fn mismatch(&self, span: Span, expected: &Ty, actual: &Ty) -> Diagnostic {
        let err = self.error(span, &format!("expected {expected}, found {actual}"));
        match expected {
            Atom("Length") => err.with_kind(Issue::Length),
            Atom("Angle") => err.with_kind(Issue::Angle),
            _ => err,
        }
    }

    fn bind(&mut self, name: &str, ty: Ty, span: Span) -> Result<()> {
        if self.program.modules[self.id].imports.contains_key(name)
            || self.program.modules[self.id].items.contains_key(name)
            || Ty::named(name).is_some()
            || self.locals.contains_key(name)
        {
            return Err(self
                .error(span, &format!("name {name} is already in use"))
                .with_kind(Issue::Duplicate));
        }
        if self.id == 0
            && let Some(types) = &mut self.query.bindings
        {
            types.insert((span.start, name.to_owned()), ty.to_string());
        }
        self.locals.insert(name.to_owned(), ty);
        Ok(())
    }

    fn statements(&mut self, statements: &[Stmt]) -> Result<()> {
        for s in statements {
            match s {
                Stmt::Let(name, expr) => {
                    let ty = self.concrete(expr)?;
                    self.bind(name, ty, expr.span)?;
                }
                Stmt::Require(test, _) => self.expect(test, &Atom("Bool"))?,
            }
        }
        Ok(())
    }

    fn concrete(&mut self, expr: &Expr) -> Result<Ty> {
        let ty = self.expr(expr)?;
        if !ty.resolved() {
            return Err(self.error(
                expr.span,
                "cannot infer the element type of an empty array or generic value",
            ));
        }
        Ok(ty)
    }

    fn expect(&mut self, expr: &Expr, expected: &Ty) -> Result<()> {
        let actual = self.expr(expr)?;
        if expected.merge(&actual).is_none() {
            return Err(self.mismatch(expr.span, expected, &actual));
        }
        Ok(())
    }

    fn element(&mut self, items: &[Expr]) -> Result<Ty> {
        let mut element = Ty::Hole;
        for item in items {
            let ty = self.expr(item)?;
            element = element.merge(&ty).ok_or_else(|| {
                self.error(
                    item.span,
                    &format!("array element type mismatch: expected {element}, found {ty}"),
                )
            })?;
        }
        Ok(element)
    }

    fn expr(&mut self, expr: &Expr) -> Result<Ty> {
        let span = expr.span;
        let ty = match &expr.kind {
            Kind::Number(s) => Ty::number(s),
            Kind::String(_) => Atom("Text"),
            Kind::Bool(_) => Atom("Bool"),
            Kind::Name(name) => {
                if let Some(ty) = self.locals.get(name) {
                    ty.clone()
                } else {
                    self.call(expr, &[], true)?
                }
            }
            Kind::Parens(inner) => self.expr(inner)?,
            Kind::Array(items) => Ty::array(self.element(items)?),
            Kind::Block(block) => {
                self.statements(&block.statements)?;
                let ty = self.expr(&block.result)?;
                for s in &block.statements {
                    if let Stmt::Let(name, _) = s {
                        self.locals.remove(name);
                    }
                }
                ty
            }
            Kind::If(test, yes, no) => {
                self.expect(test, &Atom("Bool"))?;
                let a = self.expr(yes)?;
                let b = self.expr(no)?;
                a.merge(&b).ok_or_else(|| {
                    self.error(no.span, &format!("if branches disagree: {a} and {b}"))
                })?
            }
            Kind::Match(value, arms) => self.match_arms(value, arms)?,
            Kind::For(p) => {
                let state = if let Some((name, init)) = &p.state {
                    Some((name, self.expr(init)?))
                } else {
                    None
                };
                let ty = if let Some(end) = &p.end {
                    self.expect(&p.source, &Atom("Int"))?;
                    self.expect(end, &Atom("Int"))?;
                    Atom("Int")
                } else {
                    let Array(t) = self.concrete(&p.source)? else {
                        return Err(
                            self.error(p.source.span, "for requires an array or integer range")
                        );
                    };
                    *t
                };
                self.bind(&p.name, ty, span)?;
                let ty = if let Some((name, mut ty)) = state {
                    self.bind(name, ty.clone(), span)?;
                    if !ty.resolved() {
                        // An empty seed can take its element type from the update.
                        // Recheck with that type fixed: distinct uses of the same
                        // accumulator must agree even in branches that never run.
                        let deps = self.dependencies.len();
                        let next = self.concrete(&p.body)?;
                        self.dependencies.truncate(deps);
                        ty = ty
                            .merge(&next)
                            .ok_or_else(|| self.mismatch(p.body.span, &ty, &next))?;
                        self.locals.insert(name.clone(), ty.clone());
                    }
                    self.expect(&p.body, &ty)?;
                    self.locals.remove(name);
                    ty
                } else {
                    Ty::array(self.expr(&p.body)?)
                };
                self.locals.remove(&p.name);
                ty
            }
            Kind::Tuple(items) => {
                let mut tuple = Vec::with_capacity(items.len());
                let mut weight = 1;
                for item in items {
                    let ty = self.expr(item)?;
                    weight += ty.size();
                    if weight > 4096 {
                        return Err(self.error(span, "tuple type is too large"));
                    }
                    tuple.push(ty);
                }
                Tuple(tuple)
            }
            Kind::Unary(op, inner) => {
                let t = self.expr(inner)?;
                if !(op == "-" && t.numeric() || op == "!" && t == Atom("Bool")) {
                    return Err(self.error(span, &format!("cannot apply {op} to {t}")));
                }
                t
            }
            Kind::Binary(left, op, right) => {
                let a = self.expr(left)?;
                let b = self.expr(right)?;
                a.binary(op, &b).ok_or_else(|| {
                    self.error(span, &format!("invalid operand types: {a} {op} {b}"))
                })?
            }
            Kind::Index(base, key) => self.index(base, key)?,
            Kind::Slice(base, start, end) => {
                let ty = self.concrete(base)?;
                if !matches!(ty, Array(_)) {
                    return Err(self.error(base.span, "slicing requires an array"));
                }
                for bound in start.iter().chain(end) {
                    self.expect(bound, &Atom("Int"))?;
                }
                ty
            }
            Kind::Member(base, name) => {
                if matches!(&base.kind,Kind::Name(prefix) if self.program.modules[self.id].imports.contains_key(prefix))
                {
                    self.call(expr, &[], true)?
                } else {
                    let owner = self.concrete(base)?;
                    match &owner {
                        Atom(receiver) => {
                            if self.id == 0 && self.query.end == base.span.end {
                                self.query.entries = fields(receiver)
                                    .map(|(n, t)| (n.to_owned(), format!("{receiver}.{n}: {t}")))
                                    .collect();
                            }
                            fields(receiver)
                                .find(|&(field, _)| field == name)
                                .map(|(_, ty)| builtins::ty(ty))
                        }
                        Ty::Named(module, key, args) => {
                            let fields = self.declarations[*module]
                                .functions
                                .get(key)
                                .filter(|(target, _)| matches!(target, Target::Record));
                            if self.id == 0
                                && fields.is_some()
                                && let Some(records) = &mut self.query.records
                            {
                                records.insert(span.end, (*module, key.clone()));
                            }
                            if self.id == 0
                                && self.query.end == base.span.end
                                && let Some((_, sig)) = fields
                            {
                                self.query.entries = sig
                                    .params
                                    .iter()
                                    .filter_map(|(n, t)| {
                                        let t = t.instantiate(args)?;
                                        Some((n.clone(), format!("{owner}.{n}: {t}")))
                                    })
                                    .collect();
                            }
                            fields
                                .and_then(|(_, sig)| sig.params.iter().find(|(n, _)| n == name))
                                .and_then(|(_, ty)| ty.instantiate(args))
                        }
                        _ => None,
                    }
                    .ok_or_else(|| {
                        self.error(span, &format!("{owner} has no field {name}"))
                            .with_kind(Issue::Field)
                    })?
                }
            }
            Kind::Call(callee, args) => self.call(callee, args, false)?,
        };
        self.budget = self
            .budget
            .checked_sub(ty.size())
            .filter(|_| ty.depth() <= 96)
            .ok_or_else(|| {
                self.error(span, "type checking budget exceeded")
                    .with_kind(Issue::Budget)
            })?;
        Ok(ty)
    }

    fn index(&mut self, base: &Expr, key: &Expr) -> Result<Ty> {
        let ty = self.concrete(base)?;
        let ty = if matches!(ty, Atom("Point" | "Size")) {
            Tuple(vec![Atom("Length"); 2])
        } else {
            ty
        };
        match ty {
            Array(element) => {
                self.expect(key, &Atom("Int"))?;
                Ok(*element)
            }
            Tuple(items) => {
                if let Kind::Number(n) = &key.kind
                    && Ty::number(n) == Atom("Int")
                {
                    return n
                        .parse::<usize>()
                        .ok()
                        .and_then(|i| items.get(i).cloned())
                        .ok_or_else(|| self.error(key.span, "tuple index out of bounds"));
                }
                Err(self.error(key.span, "tuple index must be an integer literal"))
            }
            _ => Err(self.error(base.span, "indexing requires an array or a tuple")),
        }
    }

    fn match_arms(&mut self, value: &Expr, arms: &[Arm]) -> Result<Ty> {
        let ty = self.expr(value)?;
        let Ty::Named(owner, key, args) = &ty else {
            return Err(self.error(value.span, "match expects a variant value"));
        };
        let decl = &self.declarations[*owner];
        let def = &self.program.modules[*owner].file.types[decl.types[key]];
        let Data::Choice(choices) = &def.data else {
            return Err(self.error(value.span, "match expects a variant value"));
        };
        let mut seen = HashSet::new();
        let mut result = Ty::Hole;
        for arm in arms {
            let (origin, tag) = self.program.modules[self.id].variant(&arm.name);
            if (origin.is_some() || arm.name.contains('.')) && origin != Some(*owner) {
                return Err(self.error(arm.span, "variant belongs to a different module"));
            }
            let Some((Target::Variant(_), sig)) = decl
                .functions
                .get(tag)
                .filter(|(_, s)| matches!(&s.result,Ty::Named(m,n,_) if m==owner && n==key))
            else {
                return Err(self.error(arm.span, &format!("unknown variant {tag} for {key}")));
            };
            if *owner != self.id && tag.starts_with('_') {
                return Err(self.error(arm.span, "private variant"));
            }
            if self.id == 0
                && let Some(records) = &mut self.query.records
            {
                records.insert(arm.span.start, (*owner, key.clone()));
            }
            if !seen.insert(tag) {
                return Err(self.error(arm.span, &format!("duplicate match arm {tag}")));
            }
            if arm.params.len() != sig.params.len() {
                return Err(self.error(
                    arm.span,
                    &format!("variant {tag} expects {} values", sig.params.len()),
                ));
            }
            for (key, (_, t)) in arm.params.iter().zip(&sig.params) {
                let t = t.instantiate(args).ok_or_else(|| {
                    self.error(arm.span, "type checking budget exceeded")
                        .with_kind(Issue::Budget)
                })?;
                if key != "_" {
                    if !t.resolved() {
                        return Err(self.error(arm.span, "cannot infer variant payload type"));
                    }
                    self.bind(key, t, arm.span)?;
                }
            }
            let body = self.expr(&arm.body)?;
            result = result.merge(&body).ok_or_else(|| {
                self.error(
                    arm.body.span,
                    &format!("match arms disagree: {result} and {body}"),
                )
            })?;
            for key in &arm.params {
                if key != "_" {
                    self.locals.remove(key);
                }
            }
        }
        if let Some((missing, _)) = choices
            .iter()
            .find(|(name, _)| !seen.contains(name.as_str()))
        {
            return Err(self.error(value.span, &format!("missing match arm for {missing}")));
        }
        Ok(result)
    }

    // Record both the callee and argument permutation. Evaluation consumes
    // this binding directly, including constructors and implicit zero-arity calls.
    fn call(&mut self, callee: &Expr, args: &[crate::ast::Argument], bare: bool) -> Result<Ty> {
        let module = &self.program.modules[self.id];
        let exports = &module.imports;
        let (namespace, name, owner) = match &callee.kind {
            Kind::Name(alias) if module.items.contains_key(alias) => {
                let (id, name) = &module.items[alias];
                ("", name.as_str(), Some(*id))
            }
            Kind::Name(name) => {
                let current = &self.declarations[self.id].functions;
                let owner = if current.contains_key(name) {
                    Some(self.id)
                } else {
                    exports
                        .get("__prelude")
                        .copied()
                        .filter(|&id| self.declarations[id].functions.contains_key(name))
                };
                ("", name.as_str(), owner)
            }
            Kind::Member(base, name) => {
                let Kind::Name(module) = &base.kind else {
                    return Err(self.error(
                        callee.span,
                        "expected a module name before the function name",
                    ));
                };
                if !exports.contains_key(module) && !builtins::module_exists(module) {
                    return Err(self
                        .error(
                            callee.span,
                            &format!("module {module} has not been imported"),
                        )
                        .with_kind(Issue::Module(module.clone())));
                }
                (module.as_str(), name.as_str(), exports.get(module).copied())
            }
            _ => return Err(self.error(callee.span, "expected a direct call to a named function")),
        };
        let signature;
        let (target, sig) = if let Some(id) = owner {
            let (target, sig) = self.declarations[id].functions.get(name).ok_or_else(|| {
                self.error(callee.span, &format!("unknown function {name}"))
                    .with_kind(Issue::Function(name.into()))
            })?;
            if id != self.id
                && (name.starts_with('_')
                    || matches!(&sig.result,Ty::Named(_,n,_) if n.starts_with('_') && !matches!(target,Target::Function(..))))
            {
                return Err(self.error(callee.span, &format!("function {name} is private")));
            }
            if let Target::Function(module, index) = target
                && *module == self.id
            {
                self.dependencies.push(*index);
            }
            (target.clone(), sig)
        } else {
            let builtin = builtins::lookup(namespace, name).ok_or_else(|| {
                let (msg, kind) = if bare {
                    (
                        format!("undefined value {name}"),
                        Issue::Undefined(name.into()),
                    )
                } else if namespace.is_empty() {
                    (
                        format!("unknown function {name}"),
                        Issue::Function(name.into()),
                    )
                } else {
                    (
                        format!("unknown standard function {namespace}.{name}"),
                        Issue::Function(format!("{namespace}.{name}")),
                    )
                };
                self.error(callee.span, &msg).with_kind(kind)
            })?;
            signature = builtin.signature();
            (Target::Builtin(builtin), &signature)
        };
        if bare && !(matches!(target, Target::Variant(_)) && sig.params.is_empty()) {
            return Err(self.error(
                callee.span,
                &format!("undefined value {name}: functions require a direct call"),
            ));
        }
        let mut keys = Vec::with_capacity(args.len());
        let mut inferred = vec![Ty::Hole; sig.generics];
        let mut used = vec![false; sig.params.len()];
        let mut named = false;
        let mut assets = HashSet::new();
        for (position, arg) in args.iter().enumerate() {
            let expr = &arg.value;
            let index = if let Some(id) = &arg.label {
                let label = &id.text;
                named = true;
                sig.params
                    .iter()
                    .position(|(n, _)| n == label)
                    .ok_or_else(|| {
                        self.error(id.span, &format!("{name} has no parameter named {label}"))
                            .with_kind(Issue::Parameter)
                    })?
            } else {
                if named {
                    return Err(self.error(
                        expr.span,
                        "positional arguments must precede named arguments",
                    ));
                }
                if position >= used.len() {
                    return Err(self.error(expr.span, &format!("too many arguments to {name}")));
                }
                position
            };
            let (param, ty) = &sig.params[index];
            if used[index] {
                return Err(self.error(
                    arg.label.as_ref().map_or(expr.span, |l| l.span),
                    &format!("argument {param} was supplied more than once"),
                ));
            }
            used[index] = true;
            keys.push(param.clone());
            if ty == &Ty::Hole {
                let actual = self.concrete(expr)?;
                match (name, &actual) {
                    ("len", Array(_)) | ("text", Atom("Real" | "Int" | "Bool" | "Text")) => (),
                    _ => {
                        return Err(
                            self.error(expr.span, &format!("{name} does not accept {actual}"))
                        );
                    }
                }
            } else {
                let actual = self.expr(expr)?;
                if ty.infer(&actual, &mut inferred).is_none() {
                    let error = self.mismatch(expr.span, ty, &actual);
                    // A fixed signature still gives the result type and the
                    // expected types for subsequent independent arguments.
                    if sig.generics > 0 {
                        return Err(error);
                    }
                    self.recover(error)?;
                    continue;
                }
            }
            if owner.is_none() && namespace == "art" {
                match param.as_str() {
                    "file" => self.asset(expr, &mut assets, name)?,
                    "inputs" => {
                        let Kind::Array(items) = &expr.kind else {
                            return Err(
                                self.error(expr.span, "inputs must be an array of string literals")
                            );
                        };
                        for item in items {
                            self.asset(item, &mut assets, "inputs")?;
                        }
                    }
                    _ => (),
                }
            }
        }
        if let Some(i) = used[..sig.required].iter().position(|v| !*v) {
            return Err(self.error(
                callee.span,
                &format!("{name} is missing argument {}", sig.params[i].0),
            ));
        }
        let result = sig.result.instantiate(&inferred).ok_or_else(|| {
            self.error(callee.span, "type checking budget exceeded")
                .with_kind(Issue::Budget)
        })?;
        if owner.is_none()
            && namespace.is_empty()
            && matches!(name, "min" | "max")
            && !result.numeric()
        {
            return Err(self.error(
                callee.span,
                "min and max require two numbers of the same type",
            ));
        }
        if owner.is_some()
            && !matches!(target, Target::Variant(_) | Target::Record)
            && inferred.iter().any(|t| !t.resolved())
            && result.resolved()
        {
            return Err(self.error(callee.span, "cannot infer generic type argument"));
        }
        self.calls.insert(
            (self.id, callee.span.start, callee.span.end),
            BoundCall { target, keys },
        );
        Ok(result)
    }

    fn asset(&mut self, expr: &Expr, paths: &mut HashSet<PathBuf>, kind: &str) -> Result<()> {
        let Kind::String(path) = &expr.kind else {
            return Err(self.error(expr.span, "asset paths must be string literals"));
        };
        let module = &self.program.modules[self.id].path;
        let path = loader::asset_path(module, path).map_err(|msg| self.error(expr.span, &msg))?;
        let ext = path.extension().and_then(|s| s.to_str());
        if kind == "typst" && ext != Some("typ") {
            return Err(self.error(expr.span, "Typst fragments must use the .typ extension"));
        }
        if kind == "pages" && !matches!(ext, Some("typ" | "pdf")) {
            return Err(self.error(expr.span, "art.pages requires a .typ or .pdf document"));
        }
        self.inputs
            .record(&path)
            .map_err(|msg| self.error(expr.span, &msg))?;
        if !paths.insert(path) {
            return Err(self.error(expr.span, "duplicate path in asset request"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
