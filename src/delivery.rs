//! Each export is an independent projection of an immutable design. The same
//! encoder and readback checks serve planning, preview and publication.
mod bleed;
mod geometry;
mod group;
mod pdf;
mod plan;
mod preview;
mod steps;

use crate::{
    artwork,
    graphics::{self, Resources},
    ir::{Artwork, DesignView, Part, Side, Variable},
    pm::{Entry, Export, Files, Format, component},
    preflight::Status,
    press,
    project::Project,
    shapes,
    topology::Topology,
    variable::Record,
};
use geometry::Geometry;
use group::{Batch, Face, Selection};
use plan::Body;
pub(crate) use plan::Plan;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) struct Request<'a> {
    pub exports: Vec<Export>,
    pub record: Option<&'a Record>,
}

pub(crate) fn defaults(
    entry: &Entry,
    design: DesignView<'_>,
    multiple: bool,
    name: Option<&str>,
) -> Vec<Export> {
    design
        .groups
        .iter()
        .flat_map(|g| group::defaults(&entry.key, g, multiple))
        .filter(|spec| name.is_none_or(|n| n == spec.name))
        .collect()
}

struct Item {
    role: &'static str,
    pages: Vec<Page>,
    steps: Vec<steps::Step>,
    margin: Option<f64>,
}

#[derive(Default, Serialize)]
struct Page {
    group: String,
    part: String,
    item: usize,
    side: Side,
    page: usize,
    art: bool,
    trim_mm: [f64; 2],
    thickness_mm: f64,
    bounds_mm: [f64; 4],
    inks: Vec<String>,
    bindings: Vec<Value>,
    variables: Vec<Variable>,
    placements: Vec<Value>,
    tiles: Vec<Value>,
    source: Value,
    source_page: Value,
    bleed: Option<bleed::Report>,
    source_tac: Value,
    rasters: Vec<Value>,
    #[serde(skip)]
    separated: bool,
}

struct Source<'a> {
    part: &'a Part,
    top: &'a Topology,
    key: String,
    index: usize,
}

impl Source<'_> {
    fn check_frames(&self, variables: &[Variable]) -> Result<bool, String> {
        let distance = match &self.part.faces[..] {
            [area] if self.part.tracks.is_empty() => shapes::clearance(area),
            _ => None,
        };
        let [x, y, r, t] = artwork::trim(self.top.bounds);
        for v in variables {
            let (a, b) = v.size_mm;
            for point in [(0., 0.), (a, 0.), (0., b), (a, b)] {
                let (u, w) = graphics::point(v.matrix_mm, point);
                let gap = distance
                    .as_ref()
                    .map_or_else(|| (u - x).min(r - u).min(w - y).min(t - w), |d| d((u, w)));
                if gap < -1e-9 {
                    return Err(format!("variable code {} is outside the trim area", v.id));
                }
            }
        }
        Ok(distance.is_some())
    }

    fn render(
        &self,
        spec: &Export,
        face: &Face<'_>,
        assets: &mut Resources,
        record: Option<&Record>,
        plan: &mut Plan,
    ) -> Result<(Page, Body), String> {
        let part = self.part;
        let [x, y, r, t] = artwork::trim(self.top.bounds);
        let mut page = Page {
            group: spec.group.clone(),
            part: self.key.clone(),
            item: self.index,
            side: face.side,
            art: face.art.is_some(),
            trim_mm: [r-x,t-y],
            thickness_mm: part.material.thickness as f64 / 1e6,
            bounds_mm: [x, y, r, t],
            tiles: part.placements.iter().map(|p| json!({
                "key": p.key, "origin_mm": graphics::mm(p.origin), "size_mm": graphics::mm(p.size)
            })).collect(),
            ..Page::default()
        };
        let mut check = |id: &str, status: &str, required: bool| {
            plan.checks.push(json!({
                "entry":spec.entry,"export":spec.name,"group":spec.group,"part":self.key,
                "side":face.side,"id":id,"status":status,"required":required
            }))
        };
        let mut source = Artwork::default();
        if let Some(art) = face.art {
            page.variables = part.plan(face.side).variables.clone();
            if !page.variables.is_empty() {
                let safe = self.check_frames(&page.variables)?;
                check("safe", if safe { "passed" } else { "unverified" }, false);
                if record.is_none() {
                    if !plan.dry_run {
                        return Err("variable artwork needs --record".into());
                    }
                    check("record", "pending", true);
                    return Ok((page, Body::PendingRecord));
                }
            }
            source.layers.clone_from(&art.layers);
            let info = assets.inspect(&source)?;
            let palette = artwork::separations::names(&source.layers, assets);
            page.separated = palette.is_ok();
            page.inks = palette.unwrap_or(info.inks);
            check(
                "separations",
                if page.separated {
                    "passed"
                } else {
                    "unverified"
                },
                false,
            );
            page.placements = info.placements;
            if let [only] = page.placements.as_slice()
                && only["source_page"].is_number()
            {
                page.source = only["source"].clone();
                page.source_page = only["source_page"].clone();
            }
            page.rasters = info
                .rasters
                .iter()
                .map(|image| json!({"id":image.id,"ppi":image.ppi,"untagged":image.untagged}))
                .collect();
            if info.rasters.iter().any(|r| r.untagged) {
                check("source_profile", "unverified", false);
            }
            let bleed = bleed::extend(part, &mut source.layers, spec.bleed_mm, assets)?;
            check(
                "bleed",
                bleed.status.code(),
                spec.bleed_mm.is_some_and(|b| b > 0.),
            );
            page.bleed = Some(bleed);
            let (status, _, tac) = press::tac::check(&source.layers, None);
            page.source_tac = tac;
            check("source_tac", status.code(), false);
        } else if let Some(mask) = face.mask {
            source.layers.clone_from(&mask.layers);
        }
        let (bytes, media) = artwork::production(
            part,
            self.top.bounds,
            &source.layers,
            assets,
            face.side,
            face.mask.is_some(),
        )?;
        page.bounds_mm = media;
        if !page.variables.is_empty() {
            pdf::codes(&bytes, media, &page.variables, record)?;
            check("variable", "passed", true);
        }
        Ok((page, Body::Ready(bytes)))
    }
}

impl Plan {
    pub fn produce(
        &mut self,
        project: &Project,
        entry: &Entry,
        design: DesignView<'_>,
        assets: &mut Resources,
        request: Request<'_>,
    ) -> Result<(), crate::diagnostic::Diagnostic> {
        let automatic = project.exports.is_empty();
        let mut geometry = Geometry::new(design.materials());
        if geometry.check_fit(design.groups, &request.exports)? {
            self.checks
                .push(json!({"entry":entry.key,"id":"fit","required":true,"status":"passed"}));
        }
        // Design constraints apply even when the output omits a constrained face.
        for (group, i, part) in design.ordered_items() {
            for (side, _) in part.printed_sides() {
                for check in &part.plan(side).checks {
                    self.checks.push(json!({"entry":entry.key,"group":group.name,"part":part.id,"item":i-group.range.start,"side":side,"id":check.id,"required":true,"status":check.status}));
                    if check.status != Status::Passed {
                        return Err(format!(
                            "required check {} is {}",
                            check.id,
                            check.status.code()
                        )
                        .into());
                    }
                }
            }
        }
        let mut scope = Scope {
            project,
            design,
            assets,
            record: request.record,
            geometry,
        };
        for spec in request.exports {
            let first = self.files.len();
            scope
                .project(self, &spec, automatic)
                .map_err(|e| project.export_error(&spec, &e))?;
            if self.files.len() > first {
                if automatic && self.exports.iter().any(|old| old.name == spec.name) {
                    return Err(project.export_error(
                        &spec,
                        "duplicate automatic export name. Declare explicit exports",
                    ));
                }
                self.exports.push(spec);
            } else if !automatic {
                return Err(project.export_error(&spec, "selection contains no content"));
            }
        }
        Ok(())
    }

    fn finish(
        &mut self,
        spec: &Export,
        batch: Batch,
        profile: Option<&press::Job>,
    ) -> Result<(), String> {
        let (item, mut body) = batch.assemble(spec)?;
        let first = &item.pages[0];
        let name = component(&spec.name)?;
        let path = match spec.files {
            Files::Group => format!("{name}.pdf"),
            Files::Item => format!("{name}/{}.pdf", component(&first.part)?),
        };
        if let Body::Ready(bytes) = &mut body {
            pdf::verify(bytes, &item.pages, matches!(item.role, "layered" | "art"))?;
            if !item.steps.is_empty() {
                *bytes = steps::encode(&item, bytes)?;
            }
            if let Some(job) = profile {
                *bytes = job
                    .pdfx4(bytes, spec.profile.as_deref().unwrap(), &path)
                    .map_err(|e| format!("{path}: {e}"))?;
            }
            if !item.steps.is_empty() {
                steps::check(&item, bytes)?;
            }
        }
        let trim = item
            .pages
            .iter()
            .all(|p| p.trim_mm == first.trim_mm)
            .then_some(first.trim_mm);
        let thickness = item
            .pages
            .iter()
            .all(|p| p.thickness_mm == first.thickness_mm)
            .then_some(first.thickness_mm);
        let meta = json!({"role":item.role,
            "profile_sha256":profile.map(press::Job::digest),"pages":item.pages,"trim_mm":trim,"thickness_mm":thickness});
        self.checks.push(
            json!({"entry":spec.entry,"export":spec.name,"path":path,"id":"pdf","required":true,
            "status":match &body { Body::PendingRecord => "pending", Body::Ready(_) => "passed" }}),
        );
        self.export(spec, path, body, meta);
        Ok(())
    }
}

struct Scope<'a> {
    project: &'a Project,
    design: DesignView<'a>,
    assets: &'a mut Resources,
    record: Option<&'a Record>,
    geometry: Geometry<'a>,
}

impl Scope<'_> {
    fn project(&mut self, plan: &mut Plan, spec: &Export, automatic: bool) -> Result<(), String> {
        let group = self
            .design
            .groups
            .iter()
            .find(|g| g.name == spec.group)
            .ok_or_else(|| format!("unknown group {}", spec.group))?;
        if spec.format == Format::Glb {
            let path = format!("{}.glb", component(&spec.name)?);
            let bytes = self.geometry.model(group, self.assets)?;
            let meta = json!({"role":"model","pages":[]});
            plan.export(spec, path, Body::Ready(bytes), meta);
            return Ok(());
        }
        let profile = spec
            .profile
            .as_deref()
            .map(|key| self.project.profile(key))
            .transpose()?;
        let mut found = false;
        let mut names = BTreeSet::new();
        let mut selection = Selection::default();
        let mut batch = Batch::default();
        for (index, i) in group.range.clone().enumerate() {
            let part = &self.design.parts[i];
            let key = part
                .id
                .clone()
                .unwrap_or_else(|| format!("{}-{:03}", group.name, index + 1));
            if !names.insert(key.clone()) {
                return Err(format!("duplicate part {key} in group {}", group.name));
            }
            if spec
                .part
                .as_ref()
                .is_some_and(|selected| Some(selected) != part.id.as_ref())
            {
                continue;
            }
            found = true;
            let top = self.geometry.topology(i, part)?;
            let source = Source {
                part,
                top,
                key,
                index,
            };
            let faces = selection
                .project(spec, part, top, group.graphic, automatic)
                .map_err(|e| format!("{}: {e}", source.key))?;
            for face in faces {
                if face.empty() {
                    continue;
                }
                let (mut page, body) =
                    source
                        .render(spec, &face, self.assets, self.record, plan)
                        .map_err(|e| format!("{} ({}): {e}", source.key, face.side))?;
                page.bindings = face.bindings;
                batch.push(page, face.steps, body);
            }
            if !batch.empty() && spec.files == Files::Item {
                plan.finish(spec, std::mem::take(&mut batch), profile.as_ref())?;
            }
        }
        if !found && let Some(part) = &spec.part {
            return Err(format!("unknown part {part} in group {}", spec.group));
        }
        selection.verify(spec)?;
        if !batch.empty() {
            plan.finish(spec, batch, profile.as_ref())?;
        }
        Ok(())
    }
}
