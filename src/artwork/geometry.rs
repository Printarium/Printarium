//! The material frame and artwork extents have different jobs. The latter
//! conservatively includes stroke width, affine transforms and bleed.
use crate::{
    graphics::{IDENTITY, Resources, Transform, compose, matrix, mm, point},
    ir::{Layer, Path, Segment},
    topology,
};
use std::{fmt::Write, sync::Arc};

pub type Bounds = [f64; 4];

pub fn material((min, max): topology::Edge) -> Bounds {
    let (x, y) = mm(min);
    let (u, v) = mm(max);
    [x, y, u, v]
}

pub fn extent(layers: &[Arc<Layer>], assets: &Resources, bounds: Bounds) -> Result<Bounds, String> {
    let mut bbox = bounds;
    for layer in layers {
        include(layer, assets, IDENTITY, &mut bbox)?;
    }
    if bbox.iter().any(|c| !c.is_finite()) {
        return Err("artwork size or offset out of range".into());
    }
    Ok(bbox)
}

fn include(layer: &Layer, assets: &Resources, m: Transform, b: &mut Bounds) -> Result<(), String> {
    let mut extend = |[l, d, r, t]: Bounds| -> Result<(), String> {
        for p in [(l, d), (l, t), (r, d), (r, t)] {
            let (x, y) = point(m, p);
            if !x.is_finite() || !y.is_finite() {
                return Err("artwork coordinates out of range".into());
            }
            b[0] = b[0].min(x);
            b[1] = b[1].min(y);
            b[2] = b[2].max(x);
            b[3] = b[3].max(y);
        }
        Ok(())
    };
    let mut path = |p: &Path, grow: f64| -> Result<(), String> {
        let mut prev = p.start;
        for seg in &p.segments {
            let [x, y, u, v] = material(topology::segment_bounds(prev, seg)?);
            extend([x - grow, y - grow, u + grow, v + grow])?;
            prev = seg.end();
        }
        Ok(())
    };
    match layer {
        Layer::Fill { region, .. } => {
            for p in region {
                path(p, 0.)?;
            }
        }
        Layer::Stroke { path: p, width, .. } => path(p, *width as f64 / 2e6)?,
        Layer::Resource(g) => extend(material(assets.get(g)?.bounds()))?,
        Layer::Bleed { layer, .. } => include(layer, assets, m, b)?,
        Layer::Clip(region, _) => {
            for p in region {
                path(p, 0.)?;
            }
        }
        Layer::Group { layers, .. } => {
            for item in layers {
                include(item, assets, m, b)?;
            }
        }
        Layer::Transform(t, child) => include(child, assets, compose(m, matrix(*t))?, b)?,
    }
    Ok(())
}
pub fn concat(out: &mut String, m: Transform) {
    for n in m {
        write!(out, "{n:.12} ").unwrap();
    }
    out.push_str("cm\n");
}

pub fn trace(out: &mut String, p: &Path) {
    let mut from = mm(p.start);
    writeln!(out, "{:.8} {:.8} m", from.0, from.1).unwrap();
    for seg in &p.segments {
        let (x, y) = mm(seg.end());
        match *seg {
            Segment::Line(_) => writeln!(out, "{x:.8} {y:.8} l").unwrap(),
            Segment::Cubic(a, b, _) => {
                let (u, v) = mm(a);
                let (w, z) = mm(b);
                writeln!(out, "{u:.8} {v:.8} {w:.8} {z:.8} {x:.8} {y:.8} c").unwrap();
            }
            Segment::Arc { center, ccw, .. } => {
                crate::dieline::arc(out, from, (x, y), mm(center), ccw)
            }
        }
        from = (x, y);
    }
    if p.closed {
        out.push_str("h\n");
    }
}
