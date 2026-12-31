//! Resolve declared exports before loading PF files. Automatic export names
//! depend on the evaluated groups and cannot narrow the entry list here.
use super::{Options, View};
use crate::{
    naming::escape,
    pm::{Entry, Export},
    project::Project,
};
use clap::ValueEnum;
use serde_json::json;
use std::{collections::HashMap, path::PathBuf};

impl View {
    pub(super) fn name(self) -> String {
        self.to_possible_value().unwrap().get_name().to_owned()
    }
}

#[derive(Clone, Copy)]
pub(super) enum Output {
    Check,
    Review(View),
    Export,
    ExportProof,
}

pub(super) struct Selection<'a> {
    pub entries: Vec<(&'a Entry, Option<Vec<Export>>)>,
    pub exports: Vec<&'a Export>,
    pub target: Output,
}

impl<'a> Selection<'a> {
    pub fn new(
        project: &'a Project,
        key: Option<&str>,
        build: Option<&Options>,
    ) -> Result<Self, String> {
        let export = build.and_then(|o| o.export.as_deref());
        let target = match (build, build.and_then(|o| o.view), export) {
            (None, _, _) => Output::Check,
            (_, Some(View::Proof), Some(_)) => Output::ExportProof,
            (_, Some(_), Some(_)) => {
                return Err("--export can only be combined with --view proof".into());
            }
            (_, Some(view), None) => Output::Review(view),
            _ => Output::Export,
        };
        let selected = |entry: &str| key.is_none_or(|k| k == entry);
        let mut exports: Vec<_> = project
            .exports
            .iter()
            .filter(|s| export.is_none_or(|name| name == s.name))
            .collect();
        if let Some(name) = export
            && exports.is_empty()
            && !project.exports.is_empty()
        {
            return Err(format!("unknown export {name}"));
        }
        exports.retain(|s| selected(&s.entry));
        let restrict =
            !project.exports.is_empty() && matches!(target, Output::Export | Output::ExportProof);
        let mut by_entry = HashMap::<_, Vec<_>>::new();
        if restrict {
            for &spec in &exports {
                by_entry
                    .entry(spec.entry.as_str())
                    .or_default()
                    .push(spec.clone());
            }
        }
        let entries: Vec<_> = project
            .entries
            .iter()
            .filter(|e| selected(&e.key))
            .filter_map(|entry| {
                let specs = by_entry.remove(entry.key.as_str());
                (!restrict || specs.is_some()).then_some((entry, specs))
            })
            .collect();
        if entries.is_empty() {
            return Err("no entry matches this selection".into());
        }
        Ok(Self {
            entries,
            exports,
            target,
        })
    }

    pub fn destination(
        &self,
        project: &Project,
        key: Option<&str>,
        opt: &Options,
    ) -> Result<(PathBuf, String), String> {
        if opt.profile.is_some() && !matches!(self.target, Output::Review(View::Softproof)) {
            return Err("--profile is only valid with --view softproof".into());
        }
        let export = opt.export.as_deref();
        let partial = matches!(self.target, Output::Export)
            && if project.exports.is_empty() {
                export.is_some() || self.entries.len() != project.entries.len()
            } else {
                self.exports.len() != project.exports.len()
            };
        if partial && opt.out.is_none() && !opt.plan {
            return Err("a subset requires a separate --out".into());
        }
        let view = opt.view.map(View::name);
        let out =
            opt.out.clone().unwrap_or_else(|| match &view {
                None if partial => "build-selection".into(),
                None => "build".into(),
                Some(name) => PathBuf::from("review").join(name).join(
                    match (export, self.entries.as_slice()) {
                        (Some(name), _) => format!("export-{}", escape(name)),
                        (None, [(entry, _)]) => escape(&entry.key),
                        _ => "ALL".into(),
                    },
                ),
            });
        if partial && std::path::absolute(&out).ok() == std::path::absolute("build").ok() {
            return Err("cannot replace all exports with a subset".into());
        }
        let scoped = partial || view.is_some();
        let owner = json!([
            project.source,
            view,
            key.filter(|_| scoped),
            export.filter(|_| scoped)
        ]);
        Ok((out, owner.to_string()))
    }
}
