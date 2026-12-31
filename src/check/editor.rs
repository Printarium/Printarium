//! Optional observations from the ordinary checker. An incomplete expression
//! can fail after its receiver or surrounding scope has already been resolved.
use super::{Checker, Diagnostic, Program, Result, Stmt, Ty, analyze};
use std::collections::{HashMap, HashSet};

// Only this query may continue after an error. No evaluation or build can
// consume partial results from the check.
pub(crate) fn editor_diagnostics(program: &Program) -> Vec<Diagnostic> {
    let mut query = EditorQuery {
        reports: Some(Reports::default()),
        ..Default::default()
    };
    let result = analyze(program, &HashMap::new(), &mut query);
    let mut reports = query.reports.unwrap();
    if let Err(error) = result
        && (reports.items.is_empty() || error.path.as_ref() == program.modules[0].path)
    {
        reports.add(error);
    }
    reports.items
}

#[derive(Default)]
struct Reports {
    items: Vec<Diagnostic>,
    failed: HashSet<String>,
    attempts: usize,
}

impl Reports {
    fn add(&mut self, error: Diagnostic) {
        // Don't blame later uses of an initializer that couldn't be checked.
        if let Some(super::Issue::Undefined(name)) = error.kind.as_deref()
            && self.failed.contains(name)
        {
            return;
        }
        self.items.push(error);
    }
}

impl Checker<'_> {
    pub(super) fn recover(&mut self, error: Diagnostic) -> Result<()> {
        let Some(reports) = self.query.reports.as_mut() else {
            return Err(error);
        };
        if self.id != 0
            || reports.attempts >= 15
            || matches!(error.kind.as_deref(), Some(super::Issue::Budget))
        {
            return Err(error);
        }
        reports.attempts += 1;
        reports.add(error);
        Ok(())
    }

    pub(super) fn entry_statements(&mut self, statements: &[Stmt]) -> Result<()> {
        if self.query.reports.is_none() || self.id != 0 {
            return self.statements(statements);
        }
        for (i, stmt) in statements.iter().enumerate() {
            if let Err(error) = self.statements(std::slice::from_ref(stmt)) {
                self.recover(error)?;
                let reports = self.query.reports.as_mut().unwrap();
                // An error may abort a nested loop, match or block before
                // its names are popped. Retain only completed outer bindings.
                let mut outer: HashSet<_> = self.program.modules[0]
                    .file
                    .inputs
                    .iter()
                    .map(|v| &v.name)
                    .collect();
                for earlier in &statements[..i] {
                    if let Stmt::Let(name, _) = earlier
                        && !reports.failed.contains(name)
                    {
                        outer.insert(name);
                    }
                }
                self.locals.retain(|name, _| outer.contains(name));
                if let Stmt::Let(name, _) = stmt
                    && !outer.contains(name)
                {
                    reports.failed.insert(name.clone());
                }
            } else if let Stmt::Let(name, _) = stmt {
                self.query.reports.as_mut().unwrap().failed.remove(name);
            }
        }
        Ok(())
    }
}

pub(crate) fn is_type(name: &str) -> bool {
    Ty::names().any(|t| t == name)
}

pub(crate) fn type_names(input: bool) -> impl Iterator<Item = &'static str> {
    Ty::names().filter(move |&name| !input || Ty::named(name).is_some_and(|ty| ty.input()))
}

// Declaration offset and name disambiguate adjacent scopes, parameters and
// the pair of variables introduced by a fold.
type BindingTypes = HashMap<(usize, String), String>;

#[derive(Default)]
pub(super) struct EditorQuery {
    reports: Option<Reports>,
    pub records: Option<HashMap<usize, (usize, String)>>,
    pub bindings: Option<BindingTypes>,
    pub end: usize,
    pub entries: Vec<(String, String)>,
}

pub(crate) fn record_fields(program: &Program) -> HashMap<usize, (usize, String)> {
    let mut query = EditorQuery {
        records: Some(HashMap::new()),
        ..Default::default()
    };
    let _ = analyze(program, &HashMap::new(), &mut query);
    query.records.unwrap()
}

pub(crate) fn binding_types(program: &Program) -> BindingTypes {
    let mut query = EditorQuery {
        bindings: Some(HashMap::new()),
        ..Default::default()
    };
    let _ = analyze(program, &HashMap::new(), &mut query);
    query.bindings.unwrap()
}

pub(crate) fn field_entries(program: &Program, end: usize) -> Vec<(String, String)> {
    let mut query = EditorQuery {
        end,
        ..Default::default()
    };
    let _ = analyze(program, &HashMap::new(), &mut query);
    query.entries
}
