//! Nominal CMYK probes for native, rectilinear art. No inference from RGB.
//! Partition on artwork vertices so narrow cells are not missed by a fixed grid.
//! These are source-side checks only, not a raster audit of the final PDF.
use crate::{
    ir::{Layer, Point, Region, Segment},
    preflight::Status,
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Default)]
struct Grid {
    x: BTreeSet<i64>,
    y: BTreeSet<i64>,
    work: usize,
}

impl Grid {
    fn region(&mut self, region: &Region) -> Option<()> {
        for path in region {
            let mut prev = path.start;
            for segment in &path.segments {
                let Segment::Line(next) = *segment else {
                    return None;
                };
                if prev.0 != next.0 && prev.1 != next.1 {
                    return None;
                }
                self.x.insert(prev.0);
                self.y.insert(prev.1);
                prev = next;
                self.work += 1;
                if self.work > 8192 {
                    return None;
                }
            }
            if !path.closed || (prev.0 != path.start.0 && prev.1 != path.start.1) {
                return None;
            }
            self.x.insert(prev.0);
            self.y.insert(prev.1);
        }
        Some(())
    }
    fn inspect(&mut self, layer: &Layer) -> Option<()> {
        self.work += 1;
        match layer {
            Layer::Fill { region, .. } => self.region(region)?,
            Layer::Bleed { layer, .. } => self.inspect(layer)?,
            Layer::Clip(region, child) => {
                self.region(region)?;
                self.inspect(child)?;
            }
            Layer::Group { layers, .. } => {
                for child in layers {
                    self.inspect(child)?;
                }
            }
            _ => return None,
        }
        Some(())
    }
}

fn centers(values: BTreeSet<i64>) -> Option<Vec<i64>> {
    let points: Vec<_> = values.into_iter().collect();
    points
        .windows(2)
        .map(|w| {
            let mid = w[0].midpoint(w[1]);
            ((w[0] as f64) < mid as f64 && (mid as f64) < w[1] as f64).then_some(mid)
        })
        .collect()
}

#[derive(Default)]
struct Probes {
    measured: usize,
    count: usize,
    above: usize,
    peak: Option<(f64, Point)>,
}

pub(crate) fn check(ink: &[Arc<Layer>], limit: Option<f64>) -> (Status, String, Value) {
    let Probes {
        measured,
        count,
        above,
        peak,
    } = probes(ink, limit).unwrap_or_default();
    let report = json!({
        "measured": measured, "count": count,
        "peak_percent": peak.map(|(p, _)| p),
        "peak_mm": peak.map(|(_, p)| crate::graphics::mm(p)),
        "limit_percent": limit,
        "above": (measured > 0 && limit.is_some()).then_some(above),
    });
    let Some((max, point)) = peak else {
        return (
            Status::Unverified,
            "TAC sampling unavailable: no measurable ink samples, non-orthogonal fill or sampling limit exceeded.".into(),
            report,
        );
    };
    let (x, y) = crate::graphics::mm(point);
    let summary =
        format!("Source CMYK TAC: {measured}/{count} samples, peak {max:.2}% @ ({x}, {y}) mm");
    let Some(limit) = limit else {
        return (
            Status::Unverified,
            format!("{summary}, no limit specified."),
            report,
        );
    };
    let status = if above > 0 {
        Status::Failed
    } else if measured < count {
        Status::Warning
    } else {
        Status::Passed
    };
    (
        status,
        format!("{summary}, limit {limit}%, samples above limit: {above}."),
        report,
    )
}

fn probes(ink: &[Arc<Layer>], limit: Option<f64>) -> Option<Probes> {
    let mut grid = Grid::default();
    for layer in ink {
        grid.inspect(layer)?;
    }
    let count = grid
        .x
        .len()
        .saturating_sub(1)
        .checked_mul(grid.y.len().saturating_sub(1))?;
    if count == 0 || count > 4096 || count.checked_mul(grid.work)? > 500_000 {
        return None;
    }
    let xs = centers(grid.x)?;
    let ys = centers(grid.y)?;
    let mut result = Probes {
        count,
        ..Default::default()
    };
    for x in xs {
        for &y in &ys {
            let Ok(sample) = crate::plates::sample(ink, (x, y), false) else {
                continue;
            };
            if sample.appearance.is_some() {
                continue;
            }
            let sum = crate::ir::PROCESS
                .map(|n| sample.tint(n))
                .iter()
                .sum::<f64>()
                * 100.;
            result.measured += 1;
            // An exact limit such as (0.8 + 0.3) * 100 may round upward.
            if limit.is_some_and(|t| sum - t > 8. * f64::EPSILON * sum) {
                result.above += 1;
            }
            if result.peak.is_none_or(|(max, _)| sum > max) {
                result.peak = Some((sum, (x, y)));
            }
        }
    }
    Some(result)
}

#[test]
fn missing_threshold_and_missing_samples_are_not_zero_ink() {
    let root = std::path::Path::new("tests/fixtures");
    let program = crate::loader::load(&root.join("swatches.pf"), Some(root)).unwrap();
    let parts = crate::eval::evaluate(&program).unwrap();
    let mut layers = parts[0].front.layers.clone();
    let (status, _, report) = check(&layers, None);
    assert_eq!(status, Status::Unverified);
    assert_eq!(report["peak_percent"], 210.);
    assert!(report["limit_percent"].is_null() && report["above"].is_null());

    let lab = layers.pop().unwrap();
    layers.truncate(1);
    assert_eq!(check(&layers, Some(110.)).0, Status::Passed);
    layers[0] = lab;
    let (status, _, report) = check(&layers, Some(110.));
    assert_eq!(status, Status::Unverified);
    assert_eq!(report["measured"], 0);
    assert_eq!(report["count"], 1);
    assert!(report["peak_percent"].is_null() && report["above"].is_null());
}
