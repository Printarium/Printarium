//! Nominal ink plates. Keep coverage in the original drawing order. Colour
//! previews mix the rendered plates, never the reverse.
use super::{Files, Frame, Paint, envelope, material, pdf, plate_form, visit_paints};
use crate::{
    graphics::{Content, Resources},
    ir::{Appearance, Color, Layer, Part},
    textures::{self, Map},
    topology,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::Arc,
};

// The side has already passed the shared ink identity and resource checks.
// A zero operand can erase a mark, but alone does not need a new output plate.
fn palette(
    layers: &[Arc<Layer>],
    assets: &Resources,
) -> Result<BTreeMap<String, Option<Appearance>>, String> {
    let mut inks = BTreeMap::new();
    let mut seen = HashSet::new();
    visit_paints(layers, |opacity| opacity > 0., &mut |paint| {
        match paint {
            Paint::Color(Color::Tints(parts)) => {
                for (ink, tint) in parts {
                    if *tint > 0. {
                        inks.insert(ink.name.clone(), ink.alternate.clone());
                    }
                }
            }
            Paint::Color(_) => {
                return Err("color separation requires explicit ink names and tints".into());
            }
            Paint::Resource(g) if seen.insert(g) => {
                let Content::Pdf(page) = &assets.get(g)?.content else {
                    return Err(format!(
                        "{} has no verifiable ink separations",
                        g.file.display()
                    ));
                };
                for name in pdf_inks(page).map_err(|e| format!("{}: {e}", g.file.display()))? {
                    let alt = page
                        .spots
                        .iter()
                        .find(|s| s.name == name)
                        .and_then(|s| s.alternate.clone());
                    inks.insert(name, alt);
                }
            }
            Paint::Resource(_) => (),
        }
        Ok(())
    })?;
    Ok(inks)
}

pub(crate) fn names(layers: &[Arc<Layer>], assets: &Resources) -> Result<Vec<String>, String> {
    Ok(palette(layers, assets)?.into_keys().collect())
}

pub(crate) fn pdf_inks(pdf: &crate::graphics::pdf::Pdf) -> Result<BTreeSet<String>, String> {
    let (doc, root) = pdf.form()?;
    let mut names = BTreeSet::new();
    plate_form::collect(&doc, root, &mut names)?;
    Ok(names)
}

// Lab D50 -> XYZ D50 -> linear sRGB (Bradford adapted) -> clipped sRGB.
// Only the preview uses this conversion. The PDF plate is always DeviceGray.
fn lab_rgb([l, a, b]: [f64; 3]) -> [u8; 3] {
    let inv = |t: f64| {
        if t > 6. / 29. {
            t * t * t
        } else {
            (t - 4. / 29.) * 108. / 841.
        }
    };
    let y = (l + 16.) / 116.;
    let x = 0.9642 * inv(y + a / 500.);
    let z = 0.8249 * inv(y - b / 200.);
    let y = inv(y);
    [
        3.1338561 * x - 1.6168667 * y - 0.4906146 * z,
        -0.9787684 * x + 1.9161415 * y + 0.033454 * z,
        0.0719453 * x - 0.2289914 * y + 1.4052427 * z,
    ]
    .map(|v| {
        let c = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * libm::pow(v, 1. / 2.4) - 0.055
        };
        (c.clamp(0., 1.) * 255.).round() as u8
    })
}

fn swatch(name: &str, alt: Option<Appearance>) -> Result<[u8; 3], String> {
    Ok(match (name, alt) {
        ("Cyan", _) => [0, 255, 255],
        ("Magenta", _) => [255, 0, 255],
        ("Yellow", _) => [255, 255, 0],
        ("Black", _) => [0, 0, 0],
        (_, Some(Appearance::Rgb(rgb))) => rgb,
        (_, Some(Appearance::Lab(lab))) => lab_rgb(lab),
        _ => {
            return Err(format!(
                "ink {name} has no verified alternate color for display"
            ));
        }
    })
}

fn mix(rgba: &mut [u8], gray: &[u8], rgb: [u8; 3]) {
    for (pixel, &g) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(gray) {
        let tint = 255 - u32::from(g);
        for (channel, solid) in pixel.iter_mut().zip(rgb) {
            let factor = 65025 - tint * (255 - u32::from(solid));
            *channel = ((u32::from(*channel) * factor + 32512) / 65025) as u8;
        }
    }
}

#[derive(Default)]
struct Output {
    found: BTreeSet<String>,
    files: Files,
    previews: u64,
}

impl Output {
    fn side(
        &mut self,
        side: &str,
        part: &Part,
        layers: &[Arc<Layer>],
        assets: &Resources,
        frame: Frame,
        inks: BTreeMap<String, Option<Appearance>>,
    ) -> Result<Value, String> {
        let map = Map::for_page(frame.media, self.previews)?;
        let mut composite = vec![255; map.pixels() as usize * 4];
        let mut plates = Vec::new();
        for (i, (name, alt)) in inks.into_iter().enumerate() {
            let rgb = swatch(&name, alt)?;
            self.found.insert(name.clone());
            // Numeric indices provide unique, portable filenames. A short ASCII
            // label makes common ink names recognisable outside the manifest.
            let label: String = name
                .chars()
                .take(36)
                .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
                .collect();
            let stem = format!("{side}-plate-{i:03}-{label}");
            let pdf = format!("{stem}.pdf");
            let png = format!("{stem}.png");
            let bytes = pdf::page(part, layers, assets, frame, None, pdf::Pass::Plate(&name))?;
            let pixels = textures::pixels(bytes.clone(), map, false)?;
            let gray: Vec<_> = pixels.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
            mix(&mut composite, &gray, rgb);
            plates.push(json!({"name":name,"pdf":pdf,"png":png,"srgb":rgb}));
            self.files.push((pdf, bytes));
            self.files.push((png, textures::encode(&gray, map, true)?));
        }
        let preview = format!("{side}-preview.png");
        self.files
            .push((preview.clone(), textures::encode(&composite, map, false)?));
        Ok(json!({
            "side":side, "plates":plates, "preview":preview, "page_mm":frame.media,
            "trim_mm":material(frame.paper), "pixels":[map.width,map.height],
            "part":part.id, "variables":part.plan(frame.side).variables, "steps":part.plan(frame.side).steps, "checks":part.plan(frame.side).checks,
        }))
    }
}

/// Render the independent ink planes and one preview for each printed side.
/// Only the main impression is separated. Other passes stay in the step plan.
pub fn separate(design: &[Arc<Part>], assets: &mut Resources) -> Result<super::Review, String> {
    // Count composites and plates before rasterizing. The first large page
    // must leave the same room for a preview as the last one.
    let mut output = Output::default();
    let mut pending = Vec::new();
    for (index, part) in design.iter().enumerate() {
        let paper = topology::resolve(part)?.bounds;
        for (tag, artwork) in part.printed_sides() {
            let side = format!("{}-{tag}", part.label(index));
            assets
                .inspect(artwork)
                .map_err(|e| format!("{side}: {e}"))?;
            let media = envelope(artwork, assets, material(paper))?;
            let frame = Frame {
                paper,
                media,
                side: tag,
                clip: false,
                paper_white: true,
            };
            let inks = palette(&artwork.layers, assets).map_err(|e| format!("{side}: {e}"))?;
            if inks.len() > 32 {
                return Err(format!(
                    "{side}: more than 32 plates on one side of a sheet"
                ));
            }
            output.previews += 1 + inks.len() as u64;
            pending.push((side, part, &artwork.layers, frame, inks));
        }
    }
    let mut sides = Vec::with_capacity(pending.len());
    for (side, part, layers, frame, inks) in pending {
        sides.push(
            output
                .side(&side, part, layers, assets, frame, inks)
                .map_err(|e| format!("{side}: {e}"))?,
        );
    }
    let meta = json!({
        "sides":sides, "inks":output.found,
        "notice":"On each plate, black means full ink and white means no ink."
    });
    Ok((output.files, meta))
}
