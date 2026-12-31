//! Only a proven solid can supply bleed. A later knockout or unknown object
//! touching the exterior invalidates earlier evidence in drawing order.
use crate::{
    artwork,
    graphics::Resources,
    ir::{Appearance, Color, Layer, Part, Region, Segment},
    preflight::Status,
    shapes,
    topology::Edge,
};
use serde::Serialize;
use std::sync::Arc;

type Result<T> = std::result::Result<T, String>;
const SIDES: [&str; 4] = ["left", "bottom", "right", "top"];
type Distances = [i64; 4];

#[derive(Serialize)]
pub(super) struct Report {
    pub status: Status,
    interior_only: bool,
    #[serde(flatten)]
    minimum: Distance,
    edges: std::collections::BTreeMap<&'static str, Distance>,
}

#[derive(Serialize)]
struct Distance {
    requested_mm: f64,
    available_mm: Option<f64>,
}

fn mm(n: i64) -> f64 {
    n as f64 / 1e6
}

// A named selection may specify the complete cut or whole sides of a rectangle.
fn selection(cut: &Region, edges: Option<&Region>) -> Result<[bool; 4]> {
    let Some(edges) = edges.filter(|e| *e != cut) else {
        return Ok([true; 4]);
    };
    let ((x, y), (u, v)) =
        shapes::rectangle(cut).map_err(|_| "edge paths must match the full curved contour")?;
    let corners = [(x, v), (x, y), (u, y), (u, v), (x, v)];
    let mut chosen = [false; 4];
    for path in edges {
        let mut from = path.start;
        for segment in &path.segments {
            let Segment::Line(to) = *segment else {
                return Err("expected a straight cut edge".into());
            };
            let i = corners
                .windows(2)
                .position(|pair| pair == [from, to] || pair == [to, from])
                .ok_or("bleed path must match a whole cut edge")?;
            if std::mem::replace(&mut chosen[i], true) {
                return Err("duplicate bleed edge".into());
            }
            from = to;
        }
    }
    Ok(chosen)
}

// Compare the actual path as well as its bounds for arcs and rounded corners.
fn coverage(cut: &Region, bounds: Edge, region: &Region) -> Option<Distances> {
    if region == cut {
        return Some([0; 4]);
    }
    let ((a, b), (c, d)) = bounds;
    let ((x, y), (u, v)) = shapes::bounds(region).ok()?;
    let extra = [
        a.checked_sub(x)?,
        b.checked_sub(y)?,
        u.checked_sub(c)?,
        v.checked_sub(d)?,
    ];
    let r = *extra.iter().min()?;
    if r < 0 {
        return None;
    }
    if shapes::rectangle(region).is_ok()
        || (extra == [r; 4] && &shapes::outset(cut, r).ok()? == region)
    {
        Some(extra)
    } else {
        None
    }
}

fn grow(cut: &Region, bounds: Edge, region: &Region, goal: Distances) -> Result<Region> {
    let have = coverage(cut, bounds, region).ok_or("bleed fill must cover the cut contour")?;
    let need = std::array::from_fn(|i| have[i].max(goal[i]));
    if need == have {
        return Ok(region.clone());
    }
    if need == [need[0]; 4] && (region == cut || shapes::rectangle(region).is_err()) {
        return shapes::outset(cut, need[0]);
    }
    let ((x, y), (u, v)) = bounds;
    let [l, b, r, t] = need;
    let sub = |a: i64, b: i64| a.checked_sub(b).ok_or("bleed coordinate overflow");
    let at = (sub(x, l)?, sub(y, b)?);
    shapes::rect(at, (sub(sub(u, -r)?, at.0)?, sub(sub(v, -t)?, at.1)?))
}

fn donor(layer: &Layer) -> Option<(&Region, &Color)> {
    let Layer::Fill {
        region,
        color,
        overprint: false,
    } = layer
    else {
        return None;
    };
    let inked = match color {
        Color::Tints(v) => v.iter().any(|(_, n)| *n > 0.),
        Color::Appearance(Appearance::Rgb(rgb)) => *rgb != [255; 3],
        Color::Appearance(Appearance::Lab(lab)) => *lab != [100., 0., 0.],
    };
    inked.then_some((region, color))
}

// A unit-opacity group is drawn inline. Other containers may hide or move a
// grant, so check the grant but retain the entire original container.
fn walk(
    node: &Arc<Layer>,
    blocked: bool,
    visit: &mut impl FnMut(&Arc<Layer>, bool) -> Result<Option<Arc<Layer>>>,
) -> Result<Option<Arc<Layer>>> {
    match node.as_ref() {
        Layer::Group { layers, opacity } => {
            let mut changes = None;
            for (i, child) in layers.iter().enumerate() {
                if let Some(updated) = walk(child, blocked || *opacity != 1., visit)? {
                    changes.get_or_insert_with(|| layers.clone())[i] = updated;
                }
            }
            if *opacity == 1. || *opacity == 0. {
                return Ok(changes.map(|layers| {
                    Arc::new(Layer::Group {
                        layers,
                        opacity: *opacity,
                    })
                }));
            }
        }
        Layer::Clip(_, child) | Layer::Transform(_, child) => {
            walk(child, true, visit)?;
        }
        _ => (),
    }
    if !blocked || matches!(node.as_ref(), Layer::Bleed { .. }) {
        visit(node, blocked)
    } else {
        Ok(None)
    }
}

pub(super) fn extend(
    part: &Part,
    layers: &mut [Arc<Layer>],
    bleed_mm: Option<f64>,
    assets: &Resources,
) -> Result<Report> {
    let bounds = shapes::extents(part.faces.iter().flatten())?;
    let cut = part
        .faces
        .first()
        .filter(|r| part.faces.len() == 1 && r.len() == 1);
    let rect = cut.is_some_and(|c| shapes::rectangle(c).is_ok());
    let [x, y, u, v] = artwork::trim(bounds);
    let inside = |ls: &[Arc<Layer>]| -> Result<bool> {
        if !rect {
            return Ok(false);
        }
        let [a, b, c, d] = artwork::layer_bounds(
            ls,
            assets,
            [(x + u) / 2., (y + v) / 2., (x + u) / 2., (y + v) / 2.],
        )?;
        Ok(a > x && b > y && c < u && d < v)
    };
    let amount = (bleed_mm.unwrap_or_default() * 1e6).round() as i64;
    let original = assets.source_boxes(layers, bounds);
    let mut actual: Option<Distances> = None;
    let mut visit = |node: &Arc<Layer>, blocked: bool| -> Result<Option<Arc<Layer>>> {
        let mut changed = None;
        let mut paint = node;
        if let Layer::Bleed { layer, edges, .. } = node.as_ref() {
            if blocked && amount > 0 {
                return Err("bleed is blocked by a clip, transform or transparency group".into());
            }
            let Some(cut) = cut else {
                if amount > 0 || edges.is_some() {
                    return Err("cannot prove bleed for a hole or multiple faces".into());
                }
                return Ok(None);
            };
            let selected = selection(cut, edges.as_ref())?;
            let goal = std::array::from_fn(|i| {
                if !selected[i] {
                    return 0;
                }
                amount
            });
            if blocked {
                return Ok(None);
            }
            paint = layer;
            if amount > 0 {
                let (region, color) = donor(layer)
                    .ok_or("automatic bleed requires an inked solid fill without overprint")?;
                let region = grow(cut, bounds, region, goal)?;
                changed = Some(Arc::new(Layer::Fill {
                    region,
                    color: color.clone(),
                    overprint: false,
                }));
                paint = changed.as_ref().unwrap();
            }
        }
        if let Some(cut) = cut
            && let Some((region, _)) = donor(paint)
            && let Some(have) = coverage(cut, bounds, region)
        {
            let prev = actual.unwrap_or_default();
            actual = Some(std::array::from_fn(|i| prev[i].max(have[i])));
        } else if actual.is_some()
            && !matches!(paint.as_ref(),Layer::Clip(region,_) if Some(region)==cut)
            && !inside(std::slice::from_ref(paint))?
        {
            actual = None;
        }
        Ok(changed)
    };
    for node in layers.iter_mut() {
        if let Some(new) = walk(node, false, &mut visit)? {
            *node = new;
        }
    }
    if let Some(page) = original {
        let ((l, b), (r, t)) = page.bleed;
        actual = Some([-l, -b, r - page.size.0, t - page.size.1]);
    }
    let interior = actual.is_none() && amount > 0 && inside(layers)?;
    let available = actual.map(|v| *v.iter().min().unwrap());
    if !interior && amount > 0 {
        // Imported boxes round through PDF points.
        let tolerance = if original.is_some() { 2_000 } else { 0 };
        for (i, &side) in SIDES.iter().enumerate() {
            if actual.is_none_or(|v| v[i] < amount - tolerance) {
                return Err(format!(
                    "cannot verify {} mm of bleed on {side}. Supply artwork or authorize a matching fill with draw.bleed",
                    mm(amount)
                ));
            }
        }
    }
    let distance = |n: Option<i64>| Distance {
        requested_mm: mm(amount),
        available_mm: n.map(mm),
    };
    Ok(Report {
        status: if interior || actual.is_some() {
            Status::Passed
        } else {
            Status::Unverified
        },
        interior_only: interior,
        minimum: distance(available),
        edges: SIDES
            .into_iter()
            .enumerate()
            .map(|(i, side)| (side, distance(actual.map(|v| v[i]))))
            .collect(),
    })
}
