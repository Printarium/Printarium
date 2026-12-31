//! Native artwork validation and reference point sampling, before output conditioning.
//! Resource nodes retain their source identity and are resolved by the consuming backend.
mod geometry;

use crate::graphics::{IDENTITY, Transform, compose, matrix};
use crate::ir::{Appearance, Artwork, Color, Graphic, Ink, Layer, Point};
use geometry::{Probe, inside, on_stroke};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Default)]
pub(crate) struct Registry<'a> {
    inks: BTreeMap<String, (Ink, String)>,
    pub placements: Vec<(Transform, &'a Arc<Graphic>)>,
    visited: usize,
}

impl<'a> Registry<'a> {
    pub fn names(self) -> Vec<String> {
        self.inks.into_keys().collect()
    }

    pub fn register(&mut self, ink: &Ink, source: &str, imported: bool) -> Result<()> {
        let (old, at) = self
            .inks
            .entry(ink.name.clone())
            .or_insert_with(|| (ink.clone(), source.to_owned()));
        let process = crate::ir::PROCESS.contains(&ink.name.as_str());
        if old != ink || (imported && !process && ink.alternate.is_none() && at != source) {
            return Err(format!(
                "conflicting or unverified definitions of ink {} at {at} and {source}",
                ink.name
            ));
        }
        Ok(())
    }

    fn visit(
        &mut self,
        layer: &'a Layer,
        mask: bool,
        at: &str,
        depth: usize,
        m: Transform,
    ) -> Result<()> {
        self.visited += 1;
        if depth > 96 || self.visited > 100_000 {
            return Err(format!("{at}: side exceeds the layer limit"));
        }
        match layer {
            Layer::Group { layers, opacity } => {
                if !(0.0..=1.0).contains(opacity) {
                    return Err(format!("{at}: group opacity is out of range"));
                }
                for (n, item) in layers.iter().enumerate() {
                    self.visit(item, mask, &format!("{at}[{n}]"), depth + 1, m)?;
                }
            }
            Layer::Bleed { layer: child, .. } | Layer::Clip(_, child) => {
                self.visit(child, mask, at, depth + 1, m)?
            }
            Layer::Transform(local, child) => {
                self.visit(child, mask, at, depth + 1, compose(m, matrix(*local))?)?
            }
            Layer::Fill {
                color, overprint, ..
            }
            | Layer::Stroke {
                color, overprint, ..
            } => match color {
                Color::Appearance(_) if *overprint => {
                    return Err(format!("{at}: overprint requires ink values"));
                }
                Color::Appearance(_) => (),
                Color::Tints(_) if mask => {
                    return Err(format!(
                        "{at}: finish masks cannot use ink values or overprint"
                    ));
                }
                Color::Tints(parts) => {
                    let mut seen = HashSet::new();
                    for (ink, value) in parts {
                        if !seen.insert(&ink.name) || !(0.0..=1.0).contains(value) {
                            return Err(format!(
                                "{at}: duplicate ink {} or tint out of range",
                                ink.name
                            ));
                        }
                        self.register(ink, at, false)?;
                    }
                }
            },
            Layer::Resource(_) if mask => {
                return Err(format!(
                    "{at}: finish masks cannot contain external resources"
                ));
            }
            Layer::Resource(g) => self.placements.push((m, g)),
        }
        Ok(())
    }
}

/// Validate all native layers of one side, even if clipped away or transparent.
/// No resource is decoded and no physical press profile is needed.
pub(crate) fn validate(artwork: &Artwork) -> Result<Registry<'_>> {
    let mut reg = Registry::default();
    for (n, layer) in artwork.layers.iter().enumerate() {
        reg.visit(layer, false, &format!("ink[{n}]"), 0, IDENTITY)?;
    }
    for (i, cover) in artwork.covers.iter().enumerate() {
        let at = format!("cover[{i}] {}", cover.recipe);
        if let Some(ink) = &cover.ink {
            reg.register(ink, &at, false)?;
        }
        for (n, layer) in cover.layers.iter().enumerate() {
            reg.visit(layer, true, &format!("{at}[{n}]"), 0, IDENTITY)?;
        }
    }
    Ok(reg)
}

#[derive(Default, Clone)]
pub(crate) struct Sample {
    pub(crate) tints: BTreeMap<String, f64>,
    pub appearance: Option<Appearance>,
    pub(crate) alpha: f64,
}

impl Sample {
    pub fn tint(&self, name: &str) -> f64 {
        self.tints.get(name).copied().unwrap_or(0.)
    }

    fn paint(&mut self, color: &Color, overprint: bool, mask: bool) -> Result<()> {
        if mask {
            self.alpha = 1.;
            return Ok(());
        }
        if !overprint {
            self.tints.clear();
            self.appearance = None;
        }
        match color {
            Color::Appearance(appearance) => self.appearance = Some(appearance.clone()),
            Color::Tints(parts) => {
                if !parts.is_empty() && self.appearance.is_some() {
                    return Err("overprinting an appearance color requires prior separation".into());
                }
                for (ink, value) in parts {
                    self.tints.insert(ink.name.clone(), *value);
                }
            }
        }
        Ok(())
    }

    fn apply(&mut self, layer: &Layer, point: Probe, mask: bool) -> Result<()> {
        match layer {
            Layer::Fill {
                region,
                color,
                overprint,
            } => {
                if inside(region, point)? {
                    self.paint(color, *overprint, mask)?;
                }
            }
            Layer::Stroke {
                path,
                color,
                width,
                overprint,
            } => {
                if on_stroke(path, *width, point)? {
                    self.paint(color, *overprint, mask)?;
                }
            }
            Layer::Group { layers, opacity } => self.group(layers, *opacity, point, mask)?,
            Layer::Bleed { layer, .. } => self.apply(layer, point, mask)?,
            Layer::Clip(region, child) => {
                if inside(region, point)? {
                    self.apply(child, point, mask)?;
                }
            }
            Layer::Transform(matrix, child) => {
                self.apply(child, geometry::inverse(*matrix, point)?, mask)?
            }
            Layer::Resource(g) => {
                return Err(format!(
                    "resolve external graphic {} before sampling ink coverage",
                    g.file.display()
                ));
            }
        }
        Ok(())
    }

    fn group(
        &mut self,
        layers: &[Arc<Layer>],
        opacity: f64,
        point: Probe,
        mask: bool,
    ) -> Result<()> {
        if opacity == 0. {
            return Ok(());
        }
        if opacity == 1. {
            for item in layers {
                self.apply(item, point, mask)?;
            }
            return Ok(());
        }
        // Compute F(b) by applying the group to the actual backdrop. Only then
        // interpolate between b and F(b), once per plate, including knocked-out plates.
        let mut after = self.clone();
        for item in layers {
            after.apply(item, point, mask)?;
        }
        if self.appearance != after.appearance {
            return Err(
                "blending appearance colors in a transparent group requires prior separation"
                    .into(),
            );
        }
        self.alpha += opacity * (after.alpha - self.alpha);
        for (name, value) in &mut self.tints {
            let end = after.tints.remove(name).unwrap_or(0.);
            *value += opacity * (end - *value);
        }
        for (name, value) in after.tints {
            self.tints.insert(name, opacity * value);
        }
        Ok(())
    }
}

pub(crate) fn inside_region(region: &crate::ir::Region, point: Point) -> Result<bool> {
    inside(region, geometry::probe(point))
}

/// Sample a previously validated layer stack, in reading coordinates (nm).
pub(crate) fn sample(layers: &[Arc<Layer>], point: Point, mask: bool) -> Result<Sample> {
    let mut sample = Sample::default();
    sample.group(layers, 1., geometry::probe(point), mask)?;
    Ok(sample)
}

#[cfg(test)]
mod tests;
