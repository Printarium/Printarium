//! Keep a file's bytes, report and declaration order together until publication.
use crate::{
    artwork::{Files, Review},
    pm::{Export, Format},
    publish,
};
use serde::Serialize;
use serde_json::{Value, json};

pub(super) enum Body {
    Ready(Vec<u8>),
    PendingRecord,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Metadata {
    Export {
        entry: String,
        export: String,
        group: String,
        format: Format,
        #[serde(flatten)]
        details: Value,
    },
    Review {
        entry: String,
        view: String,
        role: &'static str,
        #[serde(flatten)]
        proof: Option<ProofPage>,
    },
}

#[derive(Serialize)]
pub(super) struct ProofPage {
    pub export: String,
    pub source: String,
    pub source_page: u32,
}

#[derive(Serialize)]
pub(super) struct Artifact {
    pub path: String,
    #[serde(skip)]
    pub body: Body,
    #[serde(flatten)]
    pub meta: Metadata,
    #[serde(skip)]
    order: usize,
}

impl Artifact {
    pub(super) fn report(&self, dry_run: bool) -> Value {
        let mut report = json!(self);
        if !dry_run && let Body::Ready(bytes) = &self.body {
            report["sha256"] = json!(publish::digest(bytes));
            report["bytes"] = json!(bytes.len());
        }
        report
    }
}

#[derive(Default)]
pub(crate) struct Plan {
    pub(super) dry_run: bool,
    pub(super) files: Vec<Artifact>,
    pub checks: Vec<Value>,
    pub views: Vec<Value>,
    pub exports: Vec<Export>,
}

fn order(spec: &Export) -> usize {
    spec.span.map_or(0, |s| s.start)
}

impl Plan {
    pub fn new(dry_run: bool) -> Self {
        Self {
            dry_run,
            ..Self::default()
        }
    }

    pub(super) fn export(&mut self, spec: &Export, path: String, body: Body, details: Value) {
        let meta = Metadata::Export {
            entry: spec.entry.clone(),
            export: spec.name.clone(),
            group: spec.group.clone(),
            format: spec.format,
            details,
        };
        self.files.push(Artifact {
            path,
            body,
            meta,
            order: order(spec),
        });
    }

    pub(super) fn review_file(
        &mut self,
        entry: &str,
        view: &str,
        path: String,
        bytes: Vec<u8>,
        proof: Option<ProofPage>,
    ) {
        let meta = Metadata::Review {
            entry: entry.into(),
            view: view.into(),
            role: "review",
            proof,
        };
        self.files.push(Artifact {
            path,
            body: Body::Ready(bytes),
            meta,
            order: 0,
        });
    }

    pub fn review(&mut self, entry: &str, view: String, prefix: String, (files, data): Review) {
        self.views
            .push(json!({"entry":entry,"view":view,"prefix":prefix,"data":data}));
        for (name, bytes) in files {
            self.review_file(entry, &view, format!("{prefix}{name}"), bytes, None);
        }
    }

    pub fn package(
        &mut self,
        export: Option<&str>,
        proof: bool,
    ) -> Result<(Files, Vec<Value>), String> {
        if self.files.is_empty() {
            return Err(match export {
                Some(name) => format!("no content for export {name}"),
                None => "no files selected".into(),
            });
        }
        // Equal keys retain item order, including automatic exports and reviews.
        self.exports.sort_by_key(order);
        self.files.sort_by_key(|file| file.order);
        if proof {
            self.proof()?;
        }
        let mut files = Vec::with_capacity(self.files.len());
        let mut details = Vec::with_capacity(self.files.len());
        for artifact in self.files.drain(..) {
            details.push(artifact.report(self.dry_run));
            let bytes = match artifact.body {
                Body::Ready(bytes) => bytes,
                // A dry run compares pending paths with the previous snapshot.
                Body::PendingRecord if self.dry_run => Vec::new(),
                Body::PendingRecord => return Err("variable artwork needs --record".into()),
            };
            files.push((artifact.path, bytes));
        }
        Ok((files, details))
    }
}
