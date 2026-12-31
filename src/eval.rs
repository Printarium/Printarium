//! Strict PF evaluation. The host keeps the AST and the read boundary out of Design.
mod array;
mod builtin;
pub(crate) use builtin::rgb_bytes;
mod calls;
mod graphic;
mod number;
mod prelude;
mod production;
pub(crate) mod shapes;
#[cfg(test)]
mod tests;
use crate::{
    ast::{Expr, Kind, Producer, Stmt},
    check,
    diagnostic::Diagnostic,
    ir,
    loader::Program,
};
use num_bigint::BigInt;
use production::{Draft, Mask, Requirement, Step};
use std::{collections::HashMap, path::PathBuf, sync::Arc};

#[derive(Debug, Clone)]
enum Value {
    Bool(bool),
    Text(Arc<str>),
    Int(BigInt),
    Real(f64),
    Length(i64),
    Angle(i64),
    List(Arc<[Value]>),
    Prefix(Arc<array::Buffer>, usize),
    Record(Arc<Env>),
    Variant(Arc<str>, Arc<[Value]>),
    Host(Arc<prelude::Host>),
    Segment(ir::Segment),
    Path(Arc<ir::Path>),
    Color(Arc<ir::Color>),
    Ink(Arc<ir::Ink>),
    Layer(Arc<ir::Layer>),
    Graphic(graphic::Image),
    Joint(Arc<ir::Link>),
    Blank(Arc<ir::Blank>),
    Check(Arc<Requirement>),
    Part(Arc<Draft>),
    Step(Arc<Step>),
    Coverage(Arc<Mask>),
    Side(ir::Side),
    CodeFormat,
}
type Env = HashMap<String, Value>;
type Result<T> = std::result::Result<T, Diagnostic>;

const MEMORY_LIMIT: &str = "evaluation memory budget exceeded";

fn charge(remaining: &mut usize, bytes: usize) -> std::result::Result<(), &'static str> {
    *remaining = remaining.checked_sub(bytes).ok_or(MEMORY_LIMIT)?;
    Ok(())
}

pub fn evaluate(program: &Program) -> Result<ir::Design> {
    prepare(program).map(|data| data.design)
}

/// The print data is separate from the job's read permissions and resolved resources.
pub struct Prepared {
    pub design: ir::Design,
    /// Declaration order. Material instances occupy the first slots of design.
    pub groups: Vec<OutputGroup>,
    /// Static declarations. Include `resources.paths()` after rendering when publishing.
    pub inputs: Vec<PathBuf>,
    pub resources: crate::graphics::Resources,
}

pub use crate::ir::OutputGroup;

impl Prepared {
    pub fn view(&self) -> ir::DesignView<'_> {
        ir::DesignView {
            parts: &self.design,
            groups: &self.groups,
        }
    }
}

pub fn prepare(program: &Program) -> Result<Prepared> {
    prepare_with(
        program,
        crate::graphics::Resources::new(&program.root)?,
        None,
        &HashMap::new(),
    )
}

pub fn prepare_with(
    program: &Program,
    resources: crate::graphics::Resources,
    record: Option<&crate::variable::Record>,
    bindings: &HashMap<String, String>,
) -> Result<Prepared> {
    let check::Checked {
        inputs,
        params,
        calls,
    } = check::checked(program, bindings)?;
    let entry = program.modules[0]
        .file
        .entry
        .as_ref()
        .ok_or("missing emit in entry file")?;
    // Bound the interpreter stack independently of the CLI or test runner stack.
    std::thread::scope(|scope| -> Result<_> {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn_scoped(scope, move || {
                let mut vm = Eval {
                    program,
                    calls: &calls,
                    resources,
                    remaining: 1_000_000,
                    depth: 0,
                    bytes: 64 * 1024 * 1024,
                };
                let mut env = Env::new();
                for (name, expr) in &params {
                    let value = vm.expr(0, expr, &mut env)?;
                    env.insert(name.clone(), value);
                }
                vm.bindings(0, &entry.bindings, &mut env)?;
                let (groups, design) = vm.outputs(&entry.emits, &mut env, record)?;
                Ok(Prepared {
                    design,
                    groups,
                    inputs,
                    resources: vm.resources,
                })
            })
            .map_err(|e| e.to_string())?
            .join()
            .map_err(|_| "evaluation thread panicked")?
    })
}

struct Eval<'a> {
    program: &'a Program,
    calls: &'a check::Calls,
    resources: crate::graphics::Resources,
    remaining: usize,
    depth: usize,
    bytes: usize,
}
impl Eval<'_> {
    fn outputs(
        &mut self,
        emits: &[crate::ast::Emit],
        env: &mut Env,
        record: Option<&crate::variable::Record>,
    ) -> Result<(Vec<OutputGroup>, ir::Design)> {
        let mut groups = Vec::new();
        let mut material = Vec::new();
        let mut pages = Vec::new();
        for emit in emits {
            let value = self.expr(0, &emit.expr, env)?;
            let items = value.list()?;
            let error = |message: &str| self.program.error(0, emit.expr.span, message);
            let first = items
                .first()
                .ok_or_else(|| error("emit requires at least one part or graphic"))?;
            let graphic = matches!(first, Value::Graphic(_));
            let name = emit.name.clone().unwrap_or_else(|| {
                self.program.modules[0]
                    .path
                    .file_stem()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            });
            let bucket = if graphic { &mut pages } else { &mut material };
            let start = bucket.len();
            for (i, item) in items.iter().enumerate() {
                let mut draft = match item {
                    Value::Graphic(g) => g
                        .draft(&mut self.resources, &mut self.bytes, emit.expr.span)
                        .map_err(|e| error(&e))?,
                    _ => item.part()?,
                };
                if draft.id.is_none() && (graphic || emit.name.is_some()) {
                    let key = if !graphic && items.len() == 1 {
                        name.clone()
                    } else {
                        format!("{name}-{:03}", i + 1)
                    };
                    charge(&mut self.bytes, key.len()).map_err(error)?;
                    draft = draft.named(key, &mut self.bytes).map_err(|e| error(&e))?;
                }
                bucket.push(draft)
            }
            groups.push(OutputGroup {
                name,
                range: start..bucket.len(),
                graphic,
            });
        }
        // Contact indices are always material indices, including in a mixed entry.
        let count = material.len();
        for g in groups.iter_mut().filter(|g| g.graphic) {
            g.range = g.range.start + count..g.range.end + count;
        }
        material.extend(pages);
        let design = production::assemble(
            &material,
            count,
            self.program,
            emits[0].expr.span,
            &mut self.bytes,
            record,
        )?;
        Ok((groups, design))
    }

    fn bindings(&mut self, id: usize, statements: &[Stmt], env: &mut Env) -> Result<()> {
        for stmt in statements {
            match stmt {
                Stmt::Let(name, e) => {
                    let value = self.expr(id, e, env)?;
                    env.insert(name.clone(), value);
                }
                Stmt::Require(test, message) => {
                    if !self.expr(id, test, env)?.flag()? {
                        return Err(self.program.error(
                            id,
                            test.span,
                            &format!("requirement failed: {message}"),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    // A traversal has either a scalar/record accumulator or one result per item.
    // Ranges stream. The sequence and seed are evaluated once, including for
    // empty input. Diagnostics identify the iteration, never a record payload.
    fn traverse(&mut self, id: usize, p: &Producer, env: &mut Env) -> Result<Value> {
        let mut state = if let Some((_, init)) = &p.state {
            Some(self.expr(id, init, env)?)
        } else {
            None
        };
        let source = self.expr(id, &p.source, env)?;
        let end = p.end.as_ref().map(|e| self.expr(id, e, env)).transpose()?;
        let mut output = vec![];
        let mut step = |value: Value, index: usize| -> Result<()> {
            self.remaining = self
                .remaining
                .checked_sub(1)
                .ok_or("iteration budget exceeded")?;
            env.insert(p.name.clone(), value);
            if let Some((key, _)) = &p.state {
                env.insert(key.clone(), state.take().unwrap());
            }
            let result = self.expr(id, &p.body, env).map_err(|mut d| {
                if d.message.len() < 1024 {
                    let name = &p.name;
                    let label = match &env[name] {
                        Value::Int(i) if p.end.is_some() && i.bits() <= 64 => format!("{name}={i}"),
                        _ => format!("{name} at index {index}"),
                    };
                    d.message.push_str(&format!("\n  iteration {label}"));
                }
                d
            })?;
            if p.state.is_some() {
                state = Some(result);
            } else {
                charge(&mut self.bytes, size_of::<Value>())?;
                output.push(result);
            }
            Ok(())
        };
        match (source, end) {
            (xs, None) => {
                for (index, x) in xs.list()?.iter().enumerate() {
                    step(x.clone(), index)?;
                }
            }
            (Value::Int(mut i), Some(Value::Int(end))) => {
                let mut index = 0;
                while i < end {
                    step(Value::Int(i.clone()), index)?;
                    i += 1;
                    index += 1;
                }
            }
            _ => return Err("invalid iteration source".into()),
        }
        env.remove(&p.name);
        if let Some((key, _)) = &p.state {
            env.remove(key);
        }
        Ok(state.unwrap_or_else(|| Value::List(output.into())))
    }

    fn expr(&mut self, id: usize, e: &Expr, env: &mut Env) -> Result<Value> {
        if self.depth >= 512 || self.remaining == 0 {
            return Err(self.program.error(
                id,
                e.span,
                "evaluation budget exceeded (recursion depth or step count)",
            ));
        }
        self.depth += 1;
        self.remaining -= 1;
        let result = self.inner(id, e, env);
        self.depth -= 1;
        let v = result.map_err(|d| self.locate(id, e, d))?;
        let bytes = match &v {
            // Traversal results have been charged on append. Aliases share storage.
            Value::List(_)
                if matches!(
                    e.kind,
                    Kind::Name(_)
                        | Kind::Index(..)
                        | Kind::Parens(_)
                        | Kind::For(_)
                        | Kind::Block(_)
                        | Kind::Match(..)
                        | Kind::If(..)
                        | Kind::Member(..)
                ) =>
            {
                0
            }
            Value::List(xs) => size_of_val(xs.as_ref()),
            Value::Text(s) => s.len(),
            Value::Int(i) => i.bits() as usize / 8,
            Value::Path(p) => p.segments.len() * std::mem::size_of::<ir::Segment>(),
            Value::Layer(l) => match l.as_ref() {
                ir::Layer::Group { layers, .. } => layers.len() * 16,
                _ => 0,
            },
            _ => 0,
        };
        charge(&mut self.bytes, bytes + size_of::<Value>())
            .map_err(|message| self.program.error(id, e.span, message))?;
        Ok(v)
    }
    fn locate(&self, id: usize, e: &Expr, d: Diagnostic) -> Diagnostic {
        if d.path.as_os_str().is_empty() {
            self.program.error(id, e.span, &d.message)
        } else {
            d
        }
    }
    fn inner(&mut self, id: usize, e: &Expr, env: &mut Env) -> Result<Value> {
        Ok(match &e.kind {
            Kind::Name(n) => {
                if let Some(value) = env.get(n) {
                    value.clone()
                } else {
                    self.call(id, e, &[], env)?
                }
            }
            Kind::Number(n) => number::literal(n)?,
            Kind::Bool(b) => Value::Bool(*b),
            Kind::String(s) => Value::Text(s.as_str().into()),
            Kind::Parens(v) => self.expr(id, v, env)?,
            Kind::Block(block) => {
                self.bindings(id, &block.statements, env)?;
                let value = self.expr(id, &block.result, env)?;
                for stmt in &block.statements {
                    if let Stmt::Let(name, _) = stmt {
                        env.remove(name);
                    }
                }
                value
            }
            Kind::If(test, yes, no) => {
                let branch = if self.expr(id, test, env)?.flag()? {
                    yes
                } else {
                    no
                };
                self.expr(id, branch, env)?
            }
            Kind::Match(value, arms) => {
                let Value::Variant(tag, payload) = self.expr(id, value, env)? else {
                    return Err("expected a variant".into());
                };
                let arm = arms
                    .iter()
                    .find(|arm| self.program.modules[id].variant(&arm.name).1 == &*tag)
                    .ok_or("missing match arm")?;
                for (key, item) in arm.params.iter().zip(payload.iter()) {
                    if key != "_" {
                        env.insert(key.clone(), item.clone());
                    }
                }
                let value = self.expr(id, &arm.body, env)?;
                for key in &arm.params {
                    if key != "_" {
                        env.remove(key);
                    }
                }
                value
            }
            Kind::For(p) => self.traverse(id, p, env)?,
            Kind::Array(xs) | Kind::Tuple(xs) => Value::List(
                xs.iter()
                    .map(|v| self.expr(id, v, env))
                    .collect::<Result<Vec<_>>>()?
                    .into(),
            ),
            Kind::Unary(op, v) => number::unary(op, self.expr(id, v, env)?)?,
            Kind::Binary(lhs, op, rhs) => {
                let a = self.expr(id, lhs, env)?;
                if matches!(
                    (&a, op.as_str()),
                    (Value::Bool(false), "&&") | (Value::Bool(true), "||")
                ) {
                    return Ok(a);
                }
                let b = self.expr(id, rhs, env)?;
                if let (Value::List(_), Value::List(_), "==" | "!=") = (&a, &b, op.as_str()) {
                    Value::Bool((a.point()? == b.point()?) == (op == "=="))
                } else {
                    number::binary(a, op, b)?
                }
            }
            Kind::Index(base, key) => {
                let base = self.expr(id, base, env)?;
                let key = self.expr(id, key, env)?.index()?;
                base.item(key)?
            }
            Kind::Slice(base, start, end) => {
                let base = self.expr(id, base, env)?;
                let xs = base.list()?;
                let mut index = |bound: &Expr| -> Result<_> {
                    self.expr(id, bound, env)?
                        .index()
                        .map_err(|msg| self.program.error(id, bound.span, &msg))
                };
                let start = start.as_deref().map(&mut index).transpose()?.unwrap_or(0);
                let end = end.as_deref().map(index).transpose()?.unwrap_or(xs.len());
                let slice = xs
                    .get(start..end)
                    .ok_or("invalid slice: expected 0 <= start <= end <= length")?;
                Value::List(slice.into())
            }
            Kind::Member(base, key) => {
                if self.calls.contains_key(&(id, e.span.start, e.span.end)) {
                    return self.call(id, e, &[], env);
                }
                let base = self.expr(id, base, env)?;
                match &base {
                    Value::Graphic(g) => g.field(&mut self.resources, key)?,
                    Value::Blank(blank) => graphic::material(blank, key, self.bytes)?,
                    Value::Part(p) => graphic::material(&p.blank, key, self.bytes)?,
                    Value::Record(fields) => fields.get(key).ok_or("missing record field")?.clone(),
                    Value::List(pair) => {
                        pair[usize::from(matches!(key.as_str(), "y" | "h"))].clone()
                    }
                    _ => return Err(format!("invalid field {key}").into()),
                }
            }
            Kind::Call(callee, args) => self.call(id, callee, args, env)?,
        })
    }
}
