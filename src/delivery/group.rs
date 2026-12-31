//! Project a group once per export. A projection owns its local page numbers,
//! while item indices and mark identities always refer to the source group.
use super::{
    Body, Item, Page, pdf,
    steps::{self, Step},
};
use crate::{
    dieline, graphics,
    ir::{Artwork, Cover, Operation, OutputGroup, Part, Process, Side},
    pm::{self, Export, Files, Format, Mapping},
    shapes,
    topology::Topology,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(super) fn defaults(entry: &str, group: &OutputGroup, multiple: bool) -> Vec<Export> {
    let name = if multiple {
        format!("{entry}-{}", group.name)
    } else {
        group.name.clone()
    };
    let mut art = Export::new(name.clone(), entry.into(), group.name.clone());
    if !group.graphic && group.range.len() > 1 {
        art.files = Files::Item;
    }
    if group.graphic {
        return vec![art];
    }
    let mut marks = art.clone();
    marks.name.push_str("-marks");
    marks.take = BTreeSet::from(["marks".into()]);
    vec![art, marks]
}

#[derive(Default)]
pub(super) struct Selection {
    kinds: BTreeSet<String>,
}

impl Selection {
    fn take(&mut self, spec: &Export, geometry: &str, kind: &str) -> bool {
        let selected = spec.matches(geometry, kind);
        if selected {
            self.kinds.insert(kind.to_owned());
        }
        selected
    }
    pub(super) fn verify(&self, spec: &Export) -> Result<(), String> {
        for kind in &spec.take {
            if !pm::CATEGORIES.contains(&kind.as_str()) && !self.kinds.contains(kind) {
                return Err(format!("take {kind} matched no mark in the selected items"));
            }
        }
        for kind in spec.map.keys() {
            if !self.kinds.contains(kind) {
                return Err(format!("map {kind} matched no selected mark"));
            }
        }
        Ok(())
    }
}

pub(super) struct Face<'a> {
    pub side: Side,
    pub art: Option<&'a Artwork>,
    pub mask: Option<&'a Cover>,
    pub steps: Vec<Step>,
    pub bindings: Vec<Value>,
}
impl Face<'_> {
    fn add(&mut self, mut step: Step, top: &Topology, details: Value) {
        step.origin = graphics::mm(top.bounds.0);
        self.bindings.push(step.bind(details));
        self.steps.push(step);
    }
    pub fn empty(&self) -> bool {
        self.art.is_none() && self.mask.is_none() && self.steps.is_empty()
    }
}

impl Selection {
    pub fn project<'a>(
        &mut self,
        spec: &Export,
        part: &'a Part,
        top: &Topology,
        graphic: bool,
        automatic: bool,
    ) -> Result<[Face<'a>; 2], String> {
        let mut faces = Side::ALL.map(|side| {
            let art = part.artwork(side);
            let included = !art.layers.is_empty() || (graphic && side == Side::Front);
            Face {
                side,
                art: (spec.artwork() && included).then_some(art),
                mask: None,
                steps: vec![],
                bindings: vec![],
            }
        });
        if graphic || (spec.take.len() == 1 && spec.take.contains("art")) {
            return Ok(faces);
        }
        let default = Mapping::default();
        let omit_cut = automatic
            && part.faces.len() == 1
            && part.tracks.is_empty()
            && (!part.front.layers.is_empty() || !part.reverse.layers.is_empty())
            && shapes::rectangle(&part.faces[0]).is_ok();
        // Paths in the common material frame follow the first printed side.
        // A face-specific trace is already expressed in the material frame
        // and will be reflected exactly once by the PDF encoder.
        let common = faces
            .iter()
            .find(|face| face.art.is_some())
            .map_or(Side::Front, |face| face.side);
        let (_, paths) = dieline::paths(part, top)?;
        for (line, body) in paths {
            let (side, op) = line.op.map_or((common, None), |(side, index)| {
                (side, Some(&part.plan(side).steps[index]))
            });
            let kind = op.map_or(line.name, |op| op.recipe.as_str());
            if (omit_cut && op.is_none() && kind == "cut") || !self.take(spec, "paths", kind) {
                continue;
            }
            if spec.format == Format::MaskPdf {
                return Err(format!("mask-pdf cannot contain a path ({kind})"));
            }
            let label = crate::process::path_label(kind);
            let binding = details(kind, op, "path");
            let step = Step::new(
                spec.map.get(kind).unwrap_or(&default),
                kind,
                label,
                None,
                true,
                body,
            )?;
            faces[side.index()].add(step, top, binding);
        }
        let mut masks = 0;
        for (side, art) in part.printed_sides() {
            let face = &mut faces[side.index()];
            for op in &part.plan(side).steps {
                let (geometry, mask) = match &op.action {
                    Process::Trace { .. } => continue,
                    Process::Cover { index, .. } => (
                        "mask",
                        Some(art.covers.get(*index).ok_or("missing process mask")?),
                    ),
                    Process::Place { .. } => ("frame", None),
                };
                let ink = mask.and_then(|v| v.ink.as_ref());
                let kind = match op.recipe.as_str() {
                    "ink" if ink.is_some_and(|k| k.name.eq_ignore_ascii_case("white")) => "white",
                    k => k,
                };
                if !self.take(spec, if mask.is_some() { "masks" } else { "frames" }, kind) {
                    continue;
                }
                let details = details(kind, Some(op), geometry);
                if spec.format == Format::MaskPdf {
                    masks += 1;
                    if masks > 1 {
                        return Err("mask-pdf requires one selected mask per item".into());
                    }
                    face.mask = Some(mask.ok_or("mask-pdf cannot contain a frame")?);
                    face.bindings.push(details);
                    continue;
                }
                if mask.is_some_and(|m| m.needs_blend) {
                    return Err(format!(
                        "fractional spot mask for {kind} exceeds the 12-region limit"
                    ));
                }
                let label = match (&op.id, mask) {
                    (Some(id), None) => format!("{kind}/{id}"),
                    _ => kind.to_owned(),
                };
                let mut step = Step::new(
                    spec.map.get(kind).unwrap_or(&default),
                    kind,
                    &label,
                    ink,
                    false,
                    String::new(),
                )?;
                step.body = if let Some(mask) = mask {
                    steps::coverage(&mask.layers, &step.process)?
                } else {
                    steps::position(&op.action)
                };
                face.add(step, top, details);
            }
        }
        Ok(faces)
    }
}

fn details(kind: &str, op: Option<&Operation>, geometry: &str) -> Value {
    json!({"kind":kind,"geometry":geometry,"step":op.and_then(|o|o.id.as_deref()),
        "recipe":op.map_or(kind,|o|o.recipe.as_str()),"operation":op})
}

/// File boundaries are the only difference between group and item exports.
#[derive(Default)]
pub(super) struct Batch {
    pages: Vec<(Page, Body)>,
    steps: Vec<Step>,
}
impl Batch {
    pub fn empty(&self) -> bool {
        self.pages.is_empty()
    }
    pub fn push(&mut self, mut page: Page, mut steps: Vec<Step>, body: Body) {
        page.page = self.pages.len() + 1;
        for step in &mut steps {
            step.page = self.pages.len();
        }
        self.pages.push((page, body));
        self.steps.extend(steps);
    }
    pub fn assemble(self, spec: &Export) -> Result<(Item, Body), String> {
        let sources = self
            .pages
            .iter()
            .map(|(_, body)| match body {
                Body::PendingRecord => None,
                Body::Ready(bytes) => Some((bytes.as_slice(), spec.margin_mm.unwrap_or_default())),
            })
            .collect::<Option<Vec<_>>>();
        let body = match sources {
            Some(sources) => Body::Ready(pdf::assemble(&sources)?),
            None => Body::PendingRecord,
        };
        let art = self.pages.iter().any(|(page, _)| page.art);
        let role = match (art, self.steps.is_empty()) {
            (true, true) => "art",
            (true, false) => "layered",
            (false, false) => "marks",
            (false, true) => "mask",
        };
        let item = Item {
            role,
            pages: self.pages.into_iter().map(|(page, _)| page).collect(),
            steps: self.steps,
            margin: spec.margin_mm,
        };
        Ok((item, body))
    }
}
