//! Execute statically bound calls. Signature lookup, visibility, parameter order
//! and generic constraints have already been settled by the checker.
use super::*;
use check::Target;

impl Eval<'_> {
    pub(super) fn call(
        &mut self,
        id: usize,
        callee: &Expr,
        arguments: &[crate::ast::Argument],
        env: &mut Env,
    ) -> Result<Value> {
        let calls = self.calls;
        let call = calls
            .get(&(id, callee.span.start, callee.span.end))
            .ok_or("missing call binding")?;
        let mut args = Env::new();
        for (key, arg) in call.keys.iter().zip(arguments) {
            let value = self.expr(id, &arg.value, env)?;
            args.insert(key.to_owned(), value);
        }
        match &call.target {
            Target::Function(owner, index) => {
                let module = &self.program.modules[*owner];
                let f = &module.file.functions[*index];
                for param in &f.params {
                    if let Some(default) = &param.default
                        && !args.contains_key(&param.name)
                    {
                        let value = self.expr(*owner, default, &mut Env::new())?;
                        args.insert(param.name.clone(), value);
                    }
                }
                self.expr(*owner, &f.body, &mut args).map_err(|mut d| {
                    if d.message.len() < 1024 {
                        let m = &self.program.modules[id];
                        let p = crate::diagnostic::position(&m.source, callee.span.start);
                        d.message.push_str(&format!(
                            "\n  {} ← {}:{}:{}",
                            f.name,
                            m.path.display(),
                            p.line,
                            p.column
                        ));
                    }
                    d
                })
            }
            Target::Record => {
                charge(&mut self.bytes, args.len() * size_of::<(String, Value)>())?;
                Ok(Value::Record(Arc::new(args)))
            }
            Target::Variant(tag) => {
                charge(&mut self.bytes, tag.len() + args.len() * size_of::<Value>())?;
                let items = call.keys.iter().map(|k| args.remove(k).unwrap()).collect();
                Ok(Value::Variant(tag.as_str().into(), items))
            }
            Target::Builtin(f) => Ok(builtin::call(
                f.module,
                f.name,
                &self.program.modules[id].path,
                (id, callee.span),
                args,
                &mut self.bytes,
                &mut self.resources,
            )?),
        }
    }
}
