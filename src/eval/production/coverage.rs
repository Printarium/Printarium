//! Resolve coverage by membership so a technical separation can use a
//! single tint per cell. Solid unions can paint the same area repeatedly.
use super::{Env, Result, Value, charge, shapes};
use crate::ir::{Appearance, Color, Layer, Path, Region, Segment::Line};
use std::sync::Arc;

#[derive(Debug)]
pub(in crate::eval) struct Mask(Vec<Arc<Term>>);

#[derive(Debug)]
struct Term {
    areas: Vec<Arc<Region>>,
    // Bit i is set exactly where the point is inside areas[i].
    levels: Vec<f64>,
}

impl Mask {
    pub(super) fn solid(area: Region, value: f64) -> Self {
        Self(vec![Arc::new(Term {
            areas: vec![Arc::new(area)],
            levels: vec![0., value],
        })])
    }

    fn level(&self, bits: &mut usize) -> f64 {
        let mut a = 0.;
        for term in &self.0 {
            let b = term.levels[*bits % term.levels.len()];
            *bits >>= term.areas.len();
            a += (1. - a) * b;
        }
        a
    }

    pub(super) fn needs_blend(&self) -> bool {
        self.0.len() > 1 && self.0.iter().any(|t| t.fractional())
    }

    pub(super) fn layers(&self, bytes: &mut usize) -> Result<Vec<Arc<Layer>>> {
        let mut out = Vec::new();
        for term in &self.0 {
            if term.areas.len() > 1
                && let Some(rects) = term
                    .areas
                    .iter()
                    .map(|a| shapes::rectangle(a).ok())
                    .collect::<Option<Vec<_>>>()
            {
                // A contour consumer uses the path itself, ignoring PDF clips.
                // Rectangle edges partition the mask into constant-tint cells.
                let mut xs = Vec::new();
                let mut ys = Vec::new();
                for &((x, y), (u, v)) in &rects {
                    xs.extend([x, u]);
                    ys.extend([y, v]);
                }
                for axis in [&mut xs, &mut ys] {
                    axis.sort_unstable();
                    axis.dedup();
                }
                for x in xs.windows(2) {
                    for y in ys.windows(2) {
                        let bits = rects.iter().rev().fold(0, |bits, &((l, b), (r, t))| {
                            bits * 2 + usize::from((l..r).contains(&x[0]) && (b..t).contains(&y[0]))
                        });
                        let level = term.levels[bits];
                        if level > 0. {
                            charge(
                                bytes,
                                size_of::<Path>() + 4 * size_of::<crate::ir::Segment>(),
                            )?;
                            let area = shapes::rect((x[0], y[0]), (x[1] - x[0], y[1] - y[0]))?;
                            out.push(Term::cell(&[Arc::new(area)], 1, level, bytes)?);
                        }
                    }
                }
                continue;
            }
            for (bits, &level) in term.levels.iter().enumerate() {
                if level > 0. {
                    out.push(Term::cell(&term.areas, bits, level, bytes)?);
                }
            }
        }
        Ok(out)
    }
}

impl Term {
    fn fractional(&self) -> bool {
        self.levels.iter().any(|&v| v != 0. && v != 1.)
    }

    fn cell(
        areas: &[Arc<Region>],
        bits: usize,
        opacity: f64,
        bytes: &mut usize,
    ) -> Result<Arc<Layer>> {
        // Empty membership always gives zero, so every emitted cell has a
        // positive region. Its outer clip bounds all even-odd complements.
        let first = bits.trailing_zeros() as usize;
        let mut node = None;
        let mut outer = None;
        for offset in (0..areas.len()).rev() {
            let i = (first + offset) % areas.len();
            let area = &areas[i];
            charge(
                bytes,
                size_of::<Layer>() + 32 + size_of_val(area.as_slice()),
            )?;
            let mut region = (**area).clone();
            if bits & (1 << i) == 0 {
                if outer.is_none() {
                    let ((x, y), (u, v)) = shapes::bounds(&areas[first])?;
                    charge(
                        bytes,
                        size_of::<Path>() + 3 * size_of::<crate::ir::Segment>(),
                    )?;
                    outer = Some(Arc::new(Path {
                        start: (x, y),
                        segments: vec![Line((u, y)), Line((u, v)), Line((x, v))],
                        closed: true,
                    }));
                }
                region.push(outer.as_ref().unwrap().clone());
            }
            node = Some(Arc::new(match node {
                None => Layer::Fill {
                    region,
                    color: Color::Appearance(Appearance::Rgb([0; 3])),
                    overprint: false,
                },
                Some(child) => Layer::Clip(region, child),
            }));
        }
        let layer = node.unwrap();
        if opacity == 1. {
            return Ok(layer);
        }
        charge(bytes, size_of::<Layer>() + 32)?;
        Ok(Arc::new(Layer::Group {
            layers: vec![layer],
            opacity,
        }))
    }
}

pub(super) fn make(f: &str, a: &Env, bytes: &mut usize) -> Result<Value> {
    charge(bytes, size_of::<Mask>() + size_of::<Term>() + 96)?;
    let mask = if matches!(f, "solid" | "level") {
        let region = a["area"].region()?;
        charge(bytes, size_of_val(region.as_slice()))?;
        Mask::solid(region, a.get("value").map_or(Ok(1.), Value::unit)?)
    } else {
        let (left, right) = (a["a"].mask()?, a["b"].mask()?);
        let terms = left.0.iter().chain(&right.0);
        let n: usize = terms.clone().map(|t| t.areas.len()).sum();
        // Keep large alpha unions available for ordinary grayscale masks.
        if f == "union" && (n > 12 || !terms.clone().any(|t| t.fractional())) {
            charge(
                bytes,
                (left.0.len() + right.0.len()) * size_of::<Arc<Term>>(),
            )?;
            Mask(terms.cloned().collect())
        } else {
            if n > 12 {
                return Err("coverage product exceeds the 12-region limit".into());
            }
            charge(
                bytes,
                (1 << n) * size_of::<f64>() + n * size_of::<Arc<Region>>(),
            )?;
            let areas = terms.flat_map(|t| t.areas.iter().cloned()).collect();
            let levels = (0..1 << n)
                .map(|mut bits| {
                    let x = left.level(&mut bits);
                    let y = right.level(&mut bits);
                    match f {
                        "union" => x + (1. - x) * y,
                        "subtract" => x * (1. - y),
                        _ => x * y,
                    }
                })
                .collect();
            Mask(vec![Arc::new(Term { areas, levels })])
        }
    };
    Ok(Value::Coverage(Arc::new(mask)))
}
