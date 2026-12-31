//! Output profiles are resolved by PM before the colour backend runs.
pub(crate) mod tac;
use crate::{
    artwork::{self, Paint},
    graphics::{Content, Resources},
    icc,
    ir::{Appearance, Color, Layer, Part},
    textures, topology,
};
use serde_json::json;
use std::sync::Arc;
pub struct Job {
    target: icc::Profile,
    profile: Arc<[u8]>,
    digest: String,
}
impl Job {
    pub(crate) fn from_bytes(profile: Arc<[u8]>) -> Result<Self, String> {
        let digest = crate::publish::digest(&profile);
        Ok(Self {
            target: icc::parse(&profile)?,
            profile,
            digest,
        })
    }

    pub(crate) fn digest(&self) -> &str {
        &self.digest
    }

    pub(crate) fn pdfx4(
        &self,
        bytes: &[u8],
        identifier: &str,
        title: &str,
    ) -> Result<Vec<u8>, String> {
        let condition = self
            .target
            .description
            .as_deref()
            .filter(|s| crate::output_intent::check_identifier(s).is_ok())
            .unwrap_or(identifier);
        crate::output_intent::pdfx4(bytes, &self.profile, condition, title)
    }
    pub fn preview(
        &self,
        design: &[Arc<Part>],
        assets: &mut Resources,
    ) -> Result<artwork::Review, String> {
        let mut files = Vec::new();
        let mut reports = Vec::new();
        let mut remaining = textures::PIXEL_BUDGET;
        for (i, part) in design.iter().enumerate() {
            let map = textures::Map::new(topology::resolve(part)?.bounds)?;
            for (tag, artwork) in part.printed_sides() {
                assets.inspect(artwork)?;
                let layers = &artwork.layers;
                require_srgb(layers, assets)?;
                remaining = remaining
                    .checked_sub(map.pixels())
                    .ok_or("soft proof exceeds the pixel limit")?;
                let vector = artwork::display(part, layers, assets, map.bounds, tag, true)?;
                let mut rgba = textures::pixels(vector, map, false)?;
                let mut changed = 0;
                for block in rgba.chunks_mut(4096 * 4) {
                    let rgb = block
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .flat_map(|p| [p[0], p[1], p[2]])
                        .collect::<Vec<_>>();
                    let rendered = self.target.simulate(&rgb)?;
                    for (pixel, new) in block
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(rendered.as_chunks::<3>().0)
                    {
                        if pixel[3] > 0 {
                            changed += usize::from(
                                pixel[..3].iter().zip(new).any(|(&a, &b)| a.abs_diff(b) > 1),
                            );
                            pixel[..3].copy_from_slice(new);
                        }
                    }
                }
                let side = format!("{}-{tag}", part.label(i));
                let file = format!("{side}.png");
                reports.push(json!({
                    "side": side, "part":part.id, "file": file, "pixels": [map.width, map.height],
                    "changed_pixels_over_one_code": changed,
                }));
                files.push((file, textures::encode(&rgba, map, false)?));
            }
        }
        let fields = json!({
            "destination_sha256":self.digest,"space":self.target.space(),
            "source":"sRGB","display":"sRGB","intent":"relative-colorimetric",
            "black_point_compensation":false,
            "sides":reports
        });
        Ok((files, fields))
    }
}

// A preview of the composite has a known source space only for this subset.
// Never infer process values, Lab or spot tints from display pixels.
fn require_srgb(layers: &[Arc<Layer>], assets: &Resources) -> Result<(), String> {
    artwork::visit_paints(layers, |_| true, &mut |paint| match paint {
        Paint::Color(Color::Appearance(Appearance::Rgb(_))) => Ok(()),
        Paint::Color(_) => Err(concat!(
            "soft proofing supports sRGB appearance colors only. ",
            "Spot inks, separated colors and Lab are unsupported"
        )
        .into()),
        Paint::Resource(g) => match &assets.get(g)?.content {
            Content::Svg(_) => Ok(()),
            Content::Raster(img) if img.srgb => Ok(()),
            _ => Err(format!(
                "cannot verify {} as a pure sRGB source for soft proofing",
                g.file.display()
            )),
        },
    })
}

#[test]
fn invisible_group_has_no_plate_but_still_needs_a_known_source_space() {
    let root = tempfile::tempdir().unwrap();
    let assets = Resources::new(root.path()).unwrap();
    let region = crate::shapes::rect((0, 0), (1_000_000, 1_000_000)).unwrap();
    let black = Arc::new(Layer::Fill {
        region: region.clone(),
        color: Color::black(),
        overprint: false,
    });
    let clipped = Arc::new(Layer::Clip(region, black));
    let group = |opacity| {
        [Arc::new(Layer::Group {
            layers: vec![clipped.clone()],
            opacity,
        })]
    };
    assert_eq!(
        artwork::separations::names(&group(0.5), &assets).unwrap(),
        ["Black"]
    );
    let hidden = group(0.);
    assert!(
        artwork::separations::names(&hidden, &assets)
            .unwrap()
            .is_empty()
    );
    assert!(require_srgb(&hidden, &assets).unwrap_err().contains("sRGB"));
}
