//! One physical sampling map per part. Sample both sides even for bare
//! paper so a model never has to invent a backside or a material silhouette.
use crate::{
    artwork,
    graphics::{Resources, mm},
    ir::{Cover, Part, Point, Side},
    topology,
};
use hayro::{RenderCache, RenderSettings, hayro_interpret::InterpreterSettings, hayro_syntax::Pdf};
use serde_json::json;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(crate) struct Map {
    pub bounds: topology::Edge,
    pub width: u16,
    pub height: u16,
}
impl Map {
    pub fn new(bounds: topology::Edge) -> Result<Self, String> {
        let axis = |lo: i64, hi: i64| {
            // 10 px/mm is the preview sampling rate, independent of the press.
            let n = (i128::from(hi) - i128::from(lo) + 99_999) / 100_000;
            if !(1..=8192).contains(&n) {
                return Err(
                    "atlas dimensions must be between 1 and 8192 pixels per axis".to_string(),
                );
            }
            Ok(n as u16)
        };
        let (lo, hi) = bounds;
        Ok(Self {
            bounds,
            width: axis(lo.0, hi.0)?,
            height: axis(lo.1, hi.1)?,
        })
    }

    // Colour plates retain the full artwork envelope, including bleed.
    pub(crate) fn for_page([l, b, r, t]: [f64; 4], previews: u64) -> Result<Self, String> {
        let nm = |v: f64| (v * 1e6).round() as i64;
        let mut map = Self::new(((0, 0), (nm(r - l), nm(t - b))))?;
        let limit = PIXEL_BUDGET
            .checked_div(previews)
            .unwrap_or(0)
            .min(4_000_000);
        if limit == 0 {
            return Err("separation preview exceeds the pixel budget".into());
        }
        if map.pixels() > limit {
            let scale = libm::sqrt(limit as f64 / map.pixels() as f64);
            // A very narrow strip may reach one pixel on its short axis.
            let fit = |n| ((f64::from(n) * scale) as u64).clamp(1, limit) as u16;
            map.width = fit(map.width);
            map.height = fit(map.height);
        }
        Ok(map)
    }
    pub fn uv(&self, p: Point, side: Side) -> [f64; 2] {
        let (lo, hi) = self.bounds;
        let ratio = |v: i64, l: i64, h: i64| {
            (i128::from(v) - i128::from(l)) as f64 / (i128::from(h) - i128::from(l)) as f64
        };
        let x = ratio(p.0, lo.0, hi.0);
        [
            if side.is_reverse() { 1. - x } else { x },
            ratio(p.1, lo.1, hi.1),
        ]
    }
    pub(crate) fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

pub(crate) const PIXEL_BUDGET: u64 = 64_000_000;

pub(crate) fn pixels(bytes: Vec<u8>, map: Map, mask: bool) -> Result<Vec<u8>, String> {
    if map.pixels() > 16_000_000 {
        return Err("atlas exceeds 16 million pixels".into());
    }
    let doc =
        Pdf::new(bytes).map_err(|e| format!("cannot read the source page for the atlas: {e:?}"))?;
    let page = doc.pages().first().ok_or("atlas source has no pages")?;
    let (w, h) = page.render_dimensions();
    let settings = RenderSettings {
        x_scale: f32::from(map.width) / w,
        y_scale: f32::from(map.height) / h,
        width: Some(map.width),
        height: Some(map.height),
        ..Default::default()
    };
    let interpreter = InterpreterSettings {
        font_resolver: Arc::new(|_| None),
        render_annotations: false,
        ..Default::default()
    };
    let pixmap = hayro::render(page, &RenderCache::new(), &interpreter, &settings);
    Ok(if mask {
        pixmap.data().iter().map(|v| v.a).collect::<Vec<_>>()
    } else {
        pixmap
            .take_unpremultiplied()
            .into_iter()
            .flat_map(|p| [p.r, p.g, p.b, p.a])
            .collect()
    })
}
pub(crate) fn encode(raw: &[u8], map: Map, mask: bool) -> Result<Vec<u8>, String> {
    let color = if mask {
        png::ColorType::Grayscale
    } else {
        png::ColorType::Rgba
    };
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, map.width.into(), map.height.into());
    encoder.set_color(color);
    if !mask {
        encoder.set_source_srgb(png::SrgbRenderingIntent::RelativeColorimetric);
    }
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(raw))
        .map_err(|e| e.to_string())?;
    let decoded = image::load_from_memory_with_format(&data, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    if decoded.width() != u32::from(map.width)
        || decoded.height() != u32::from(map.height)
        || decoded.as_bytes() != raw
    {
        return Err("atlas pixels changed on readback".into());
    }
    Ok(data)
}

impl Map {
    pub(crate) fn sample(
        self,
        part: &Part,
        assets: &mut Resources,
        remaining: &mut u64,
        masks: bool,
        mut emit: impl FnMut(Side, Option<&Cover>, Vec<u8>),
    ) -> Result<(), String> {
        for side in Side::ALL {
            let artwork = part.artwork(side);
            assets.inspect(artwork)?;
            for cover in std::iter::once(None).chain(artwork.covers.iter().map(Some)) {
                let layers = cover.map_or(&artwork.layers, |c| &c.layers);
                *remaining = remaining
                    .checked_sub(self.pixels())
                    .ok_or("atlas pixel budget exceeded")?;
                let mask = cover.is_some();
                // GLB skips mask rasterization, but retains coverage and drawing limits.
                let vector = artwork::display(part, layers, assets, self.bounds, side, !mask)?;
                if !mask || masks {
                    let raw = pixels(vector, self, mask)?;
                    emit(side, cover, encode(&raw, self, mask)?);
                }
            }
        }
        Ok(())
    }
}

pub fn build(design: &[Arc<Part>], assets: &mut Resources) -> Result<artwork::Review, String> {
    let mut files = Vec::new();
    let mut entries = Vec::new();
    let mut remaining = PIXEL_BUDGET;
    for (sheet, item) in design.iter().enumerate() {
        let map = Map::new(topology::resolve(item)?.bounds)?;
        let (x, y) = mm(map.bounds.0);
        let (r, t) = mm(map.bounds.1);
        let add = |side: Side, cover: Option<&Cover>, png| {
            let suffix = if cover.is_some() {
                format!("-mask-{:03}", entries.len())
            } else {
                String::new()
            };
            let file = format!("{}-{side}{suffix}.png", item.label(sheet));
            entries.push(json!({
                "file":file,"sheet":sheet,"side":side,"part":item.id,
                "channel":cover.map_or("ink", |c| c.id.as_deref().unwrap_or(&c.recipe)),
                "recipe":cover.map(|c| &c.recipe), "id":cover.and_then(|c| c.id.as_ref()),
                "ink":cover.and_then(|c| c.ink.as_ref()).map(|ink| &ink.name),
                "origin_mm":[x,y],"size_mm":[r-x,t-y],"pixels":[map.width,map.height],
                "u_from_front":if side.is_reverse() {"1-u"}else{"u"},"first_row":"top"
            }));
            files.push((file, png));
        };
        map.sample(item, assets, &mut remaining, true, add)?;
    }
    Ok((files, json!({"atlases":entries})))
}

#[test]
fn separation_previews_share_the_budget_and_keep_the_page_extent() {
    let page = [0., 0., 148., 210.];
    let single = Map::for_page(page, 3).unwrap();
    assert_eq!((single.width, single.height), (1480, 2100));
    let large = [0., 0., 400., 400.];
    assert_eq!(Map::for_page(large, 16).unwrap().pixels(), 4_000_000);
    assert!(Map::for_page(large, 17).unwrap().pixels() * 17 <= PIXEL_BUDGET);
    let book = Map::for_page(page, 32 * 3).unwrap();
    assert_eq!(book.bounds, single.bounds);
    assert!(book.pixels() * 96 <= PIXEL_BUDGET);
    assert!(book.width > 670 && book.height > 960);
    let strip = Map::for_page([0., 0., 0.1, 819.2], PIXEL_BUDGET).unwrap();
    assert_eq!(strip.pixels(), 1);
    assert!(Map::for_page(page, PIXEL_BUDGET + 1).is_err());
}

#[test]
fn physical_uv_is_independent_of_pose() {
    let map = Map::new(((-30_000_000, -16_000_000), (130_000_000, 144_000_000))).unwrap();
    assert_eq!((map.width, map.height), (1600, 1600));
    let p = (90_000_000, 48_000_000);
    assert_eq!(map.uv(p, Side::Front), [0.75, 0.4]);
    assert_eq!(map.uv(p, Side::Reverse), [0.25, 0.4]);
}

#[test]
fn model_checks_and_charges_finishes_but_emits_only_both_inks() {
    use crate::ir::{Art, Graphic, Layer};
    let tmp = tempfile::tempdir().unwrap();
    let mut assets = Resources::new(tmp.path()).unwrap();
    let mut part = Part::default();
    part.front.covers.push(Cover {
        recipe: "varnish".into(),
        ..Default::default()
    });
    let map = Map::new(((0, 0), (100_000, 100_000))).unwrap();
    let mut remaining = 3;
    let mut sides = Vec::new();
    map.sample(
        &part,
        &mut assets,
        &mut remaining,
        false,
        |side, cover, _| {
            assert!(cover.is_none());
            sides.push(side);
        },
    )
    .unwrap();
    assert_eq!(sides, Side::ALL);
    assert_eq!(remaining, 0);

    let missing = Graphic {
        file: "missing.svg".into(),
        size: None,
        art: Art::Svg,
    };
    part.front.covers[0]
        .layers
        .push(Arc::new(Layer::Resource(Arc::new(missing))));
    let err = map
        .sample(&part, &mut assets, &mut remaining, false, |_, _, _| {})
        .unwrap_err();
    assert!(err.contains("finish mask"), "{err}");
}
