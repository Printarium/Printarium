//! A PF Graphic can be placed as a layer or emitted as a full page.
//! A local frame owns a clipped drawing and never enters the resource cache.
use super::{Draft, Env, Value, builtin::items, charge, shapes};
use crate::{
    ast::Span,
    graphics::{Content, PageBoxes, Resources},
    ir::*,
    loader,
};
use std::{path::Path as FilePath, sync::Arc};
type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone)]
pub(super) enum Image {
    Resource(Arc<Graphic>),
    Frame(Point, Arc<Layer>),
}

fn point((x, y): Point) -> Value {
    Value::List([Value::Length(x), Value::Length(y)].into())
}
fn dimension(size: Point, key: &str) -> Result<Value> {
    match key {
        "size" => Ok(point(size)),
        "width" => Ok(Value::Length(size.0)),
        "height" => Ok(Value::Length(size.1)),
        _ => Err(format!("invalid dimension {key}")),
    }
}

pub(super) fn material(blank: &Blank, key: &str, bytes: usize) -> Result<Value> {
    if key == "thickness" {
        return Ok(Value::Length(blank.material.thickness));
    }
    if key == "region" {
        let count: usize = blank.faces.iter().map(Vec::len).sum();
        if count > bytes / size_of::<Value>() {
            return Err(super::MEMORY_LIMIT.into());
        }
        return Ok(Value::List(
            blank
                .faces
                .iter()
                .flatten()
                .cloned()
                .map(Value::Path)
                .collect(),
        ));
    }
    let ((x, y), (u, v)) = shapes::extents(blank.faces.iter().flatten())?;
    let w = u.checked_sub(x).ok_or("material width overflow")?;
    let h = v.checked_sub(y).ok_or("material height overflow")?;
    dimension((w, h), key)
}

impl Image {
    fn layer(&self) -> Arc<Layer> {
        match self {
            Self::Frame(_, layer) => layer.clone(),
            Self::Resource(g) => Arc::new(Layer::Resource(g.clone())),
        }
    }
    fn boxes(&self, resources: &mut Resources) -> Result<PageBoxes> {
        let size = match self {
            Self::Resource(g) => match g.size {
                None => return resources.page_boxes(g),
                Some(s) => s,
            },
            Self::Frame(size, _) => *size,
        };
        Ok(PageBoxes::plain(size))
    }

    pub(super) fn draft(
        &self,
        resources: &mut Resources,
        bytes: &mut usize,
        span: Span,
    ) -> Result<Arc<Draft>> {
        Draft::page(self.boxes(resources)?.size, self.layer(), bytes, span)
    }

    pub(super) fn field(&self, resources: &mut Resources, key: &str) -> Result<Value> {
        if key == "layer" {
            return Ok(Value::Layer(self.layer()));
        }
        if matches!(
            key,
            "width" | "height" | "size" | "trim" | "bounds" | "bleed"
        ) {
            let boxes = self.boxes(resources)?;
            let (lo, hi) = match key {
                "trim" => ((0, 0), boxes.size),
                "bounds" => boxes.bounds,
                "bleed" => boxes.bleed,
                _ => return dimension(boxes.size, key),
            };
            return Ok(Value::List([point(lo), point(hi)].into()));
        }
        let (baseline, bounds) = match self {
            Self::Resource(g) => {
                let page = resources.resolve(g)?;
                let bounds = match &page.content {
                    Content::Raster(img) => img.ink_bounds(),
                    _ => None,
                };
                (page.baseline, bounds)
            }
            Self::Frame(..) => (None, None),
        };
        Ok(match key {
            "has_baseline" => Value::Bool(baseline.is_some()),
            "baseline" => {
                Value::Length(baseline.ok_or("graphic has no unique horizontal baseline")?)
            }
            "has_ink" => Value::Bool(bounds.is_some()),
            "ink_min" | "ink_max" => {
                let (min, max) =
                    bounds.ok_or("cannot determine the exact ink bounds of this graphic")?;
                point(if key == "ink_min" { min } else { max })
            }
            _ => return Err(format!("invalid graphic metric {key}")),
        })
    }
}

pub(super) fn art(
    f: &str,
    module: &FilePath,
    a: &Env,
    resources: &mut Resources,
    bytes: &mut usize,
) -> Result<Value> {
    let size = a.get("size").map(Value::point).transpose()?;
    if size.is_some_and(|(w, h)| w <= 0 || h <= 0) {
        return Err("graphic dimensions must be positive".into());
    }
    if f == "frame" {
        let size = size.unwrap();
        let bounds = shapes::rect((0, 0), size)?;
        shapes::reserve(bytes, &bounds)?;
        charge(
            bytes,
            a["layers"].list()?.len() * size_of::<Arc<Layer>>() + 2 * size_of::<Layer>(),
        )?;
        let drawing = Layer::Group {
            layers: a["layers"].layers()?,
            opacity: 1.0,
        };
        let layer = Layer::Clip(bounds, Arc::new(drawing));
        return Ok(Value::Graphic(Image::Frame(size, Arc::new(layer))));
    }
    let file = loader::asset_path(module, &a["file"].text()?)?;
    let art = match f {
        "pages" => {
            let pages = resources.pages(&file)?;
            if pages.len() > *bytes / size_of::<Value>() {
                return Err(super::MEMORY_LIMIT.into());
            }
            return Ok(Value::List(
                pages
                    .into_iter()
                    .map(|g| Value::Graphic(Image::Resource(g)))
                    .collect(),
            ));
        }
        "typst" => {
            let mut params = vec![];
            for v in items(a.get("params"))? {
                let pair = v.list()?;
                let k = pair[0].text()?;
                if k.is_empty()
                    || !k.bytes().enumerate().all(|(i, c)| {
                        c.is_ascii_alphabetic() || c == b'_' || i != 0 && c.is_ascii_digit()
                    })
                {
                    return Err("invalid Typst parameter name".into());
                }
                params.push((k.to_string(), pair[1].text()?.to_string()))
            }
            params.sort();
            if params.windows(2).any(|w| w[0].0 == w[1].0) {
                return Err("duplicate Typst parameter".into());
            }
            let inputs = items(a.get("inputs"))?
                .iter()
                .map(|v| loader::asset_path(module, &v.text()?))
                .collect::<Result<Vec<_>>>()?;
            Art::Typst { params, inputs }
        }
        "svg" => Art::Svg,
        "raster" => Art::Raster,

        _ => return Err("unknown asset format".into()),
    };
    Ok(Value::Graphic(Image::Resource(Arc::new(Graphic {
        file,
        size,
        art,
    }))))
}
