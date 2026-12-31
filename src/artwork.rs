//! One physical frame for the artwork, proof and display branches.
mod color;
mod geometry;
pub(crate) use color::separation;
pub(crate) use geometry::{concat, trace};
mod pdf;
mod plate_form;
pub(crate) mod separations;

pub use separations::separate;

use crate::{
    graphics::Resources,
    ir::{Artwork, Color, Graphic, Layer, Part, Side},
    topology,
};
use geometry::{Bounds, extent, material};
pub(crate) use geometry::{extent as layer_bounds, material as trim};
use serde_json::{Value, json};
use std::sync::Arc;

pub type Files = Vec<(String, Vec<u8>)>;

/// Source colour checks ignore placement and clipping. A separation only
/// counts contributing groups, while soft proofing must inspect every source.
pub(crate) enum Paint<'a> {
    Color(&'a Color),
    Resource(&'a Graphic),
}

pub(crate) fn visit_paints<'a>(
    layers: &'a [Arc<Layer>],
    include_group: fn(f64) -> bool,
    visit: &mut impl FnMut(Paint<'a>) -> Result<(), String>,
) -> Result<(), String> {
    for layer in layers {
        match layer.as_ref() {
            Layer::Fill { color, .. } | Layer::Stroke { color, .. } => visit(Paint::Color(color))?,
            Layer::Resource(g) => visit(Paint::Resource(g))?,
            Layer::Group { layers, opacity } => {
                if include_group(*opacity) {
                    visit_paints(layers, include_group, visit)?;
                }
            }
            Layer::Bleed { layer, .. } | Layer::Clip(_, layer) | Layer::Transform(_, layer) => {
                visit_paints(std::slice::from_ref(layer), include_group, visit)?;
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Frame {
    paper: topology::Edge,
    media: Bounds,
    side: Side,
    clip: bool,
    paper_white: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Target {
    Proof,
    Artwork,
    Svg,
}

pub type Review = (Files, Value);
pub fn build(
    job: crate::ir::DesignView<'_>,
    assets: &mut Resources,
    target: Target,
) -> Result<Review, String> {
    let mut files = Files::new();
    let mut report = Vec::new();
    for (group, i, part) in job.ordered_items() {
        let topology = topology::resolve(part)?;
        let paper = topology.bounds;
        let trim = material(paper);
        let dieline = if target == Target::Proof && !group.graphic {
            Some(crate::dieline::from_topology(part, &topology)?)
        } else {
            None
        };
        for (tag, artwork) in part.printed_sides() {
            let side = format!("{}-{tag}", part.label(i));
            if target == Target::Svg && !artwork.covers.is_empty() {
                return Err("SVG export cannot preserve separate finishing steps".into());
            }
            let inspection = assets
                .inspect(artwork)
                .map_err(|e| format!("{side}: {e}"))?;
            let envelope = envelope(artwork, assets, trim)?;
            let layers = &artwork.layers;
            if target == Target::Svg {
                let bytes = crate::svg_export::export(layers, assets, envelope)?;
                verify_svg(&bytes, envelope)?;
                files.push((format!("{side}.svg"), bytes));
                continue;
            }
            let media = if target == Target::Proof {
                let [x, y, u, v] = trim;
                [x - 3., y - 3., u + 3., v + 3.]
            } else {
                envelope
            };
            let frame = Frame {
                paper,
                media,
                side: tag,
                clip: target == Target::Proof,
                paper_white: false,
            };
            let drawing = pdf::page(
                part,
                layers,
                assets,
                frame,
                dieline.as_deref(),
                pdf::Pass::Ink,
            )?;
            let mut info = json!({
                "group":group.name, "item":i-group.range.start, "side":side, "part":part.id, "trim_mm":trim, "page_mm":media, "clipped":frame.clip,
                "artwork_envelope_mm":envelope,
                "variables":part.plan(tag).variables, "steps":part.plan(tag).steps, "checks":part.plan(tag).checks,
                "structure_matrix_mm":if tag.is_reverse() { crate::graphics::reflection(paper) } else { crate::graphics::IDENTITY },
            });
            info["placements"] = Value::Array(inspection.placements);
            info["inks"] = json!(inspection.inks);
            files.push((format!("{side}.pdf"), drawing));
            let mut finishes = Vec::new();
            for (n, cover) in artwork.covers.iter().enumerate() {
                let file = format!("{side}-mask-{n:03}.pdf");
                let data = pdf::page(part, &cover.layers, assets, frame, None, pdf::Pass::Mask)?;
                finishes.push(json!({
                    "name":cover.id.as_ref().unwrap_or(&cover.recipe),
                    "recipe":cover.recipe, "id":cover.id, "file":file,
                    "ink":cover.ink.as_ref().map(|ink| &ink.name),
                }));
                files.push((file, data));
            }
            info["coverage"] = json!(finishes);
            report.push(info);
        }
        if let Some(bytes) = dieline {
            files.push((format!("{}-tool.pdf", part.label(i)), bytes));
        }
    }
    Ok((files, json!({"sides":report})))
}
/// Render exactly one production action. A finish never expands the ink envelope.
pub(crate) fn production(
    part: &Part,
    paper: topology::Edge,
    layers: &[Arc<Layer>],
    assets: &Resources,
    side: Side,
    mask: bool,
) -> Result<(Vec<u8>, Bounds), String> {
    let media = extent(layers, assets, material(paper))?;
    let frame = Frame {
        paper,
        media,
        side,
        clip: false,
        paper_white: false,
    };
    let pass = if mask {
        pdf::Pass::Mask
    } else {
        pdf::Pass::Ink
    };
    let bytes = pdf::page(part, layers, assets, frame, None, pass)?;
    Ok((bytes, media))
}
fn envelope(artwork: &Artwork, assets: &Resources, trim: Bounds) -> Result<Bounds, String> {
    let main = extent(&artwork.layers, assets, trim)?;
    artwork
        .covers
        .iter()
        .try_fold(main, |bounds, cover| extent(&cover.layers, assets, bounds))
}

/// Reuse the resolved colour operands, transforms and clip without any
/// proof annotation. Finishing steps sample only alpha on transparent paper.
pub(crate) fn display(
    part: &Part,
    layers: &[Arc<Layer>],
    assets: &Resources,
    paper: topology::Edge,
    side: Side,
    white: bool,
) -> Result<Vec<u8>, String> {
    let frame = Frame {
        paper,
        media: material(paper),
        side,
        clip: true,
        paper_white: white,
    };
    pdf::page(part, layers, assets, frame, None, pdf::Pass::Ink)
}
fn verify_svg(bytes: &[u8], [x, y, r, t]: Bounds) -> Result<(), String> {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let xml = roxmltree::Document::parse(text)
        .map_err(|e| format!("could not read back the exported SVG: {e}"))?;
    let root = xml.root_element();
    if root.tag_name().name() != "svg"
        || root.attribute("viewBox") != Some(format!("0 0 {} {}", r - x, t - y).as_str())
    {
        return Err("SVG viewport differs from the requested page size".into());
    }
    for node in root.descendants().filter(|n| n.is_element()) {
        if matches!(node.tag_name().name(), "script" | "text" | "foreignObject")
            || node.attributes().any(|a| {
                a.name() == "href"
                    && !(a.value().starts_with('#')
                        || a.value().starts_with("data:image/png;base64,"))
            })
        {
            return Err(
                "exported SVG contains external references, active content or live text".into(),
            );
        }
    }
    Ok(())
}
