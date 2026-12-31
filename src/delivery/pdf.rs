//! Assemble existing page trees without flattening their colour spaces.
use crate::{
    graphics,
    ir::Variable,
    textures::{self, Map},
};
use lopdf::{Document, Object, dictionary};
use std::num::NonZeroUsize;

pub(super) const PT: f64 = 72. / 25.4;
pub(super) fn pdf_err(e: lopdf::Error) -> String {
    format!("invalid production PDF: {e}")
}
pub(super) fn boxes(doc: &Document, page: lopdf::ObjectId, key: &[u8]) -> Result<[f64; 4], String> {
    let nums = doc
        .get_dictionary(page)
        .and_then(|d| d.get(key))
        .and_then(Object::as_array)
        .map_err(pdf_err)?;
    if nums.len() != 4 {
        return Err("expected a rectangular page box".into());
    }
    let mut out = [0.; 4];
    for (v, n) in out.iter_mut().zip(nums) {
        *v = n.as_float_f64().map_err(pdf_err)? / PT;
    }
    Ok(out)
}
pub(super) fn media(page: &mut lopdf::Dictionary, [x, y, r, t]: [f64; 4]) -> Result<(), String> {
    if (r - x).max(t - y) * PT > 14400. {
        return Err("page margin exceeds PDF size limit".into());
    }
    // This operation can only expand a page. Preserve the original PDF
    // coordinates wherever rounding the mm conversion would move inward.
    let mut bounds = page
        .get(b"MediaBox")
        .and_then(Object::as_array)
        .map_err(pdf_err)?
        .clone();
    for (i, (&mm, value)) in [x, y, r, t].iter().zip(&mut bounds).enumerate() {
        let old = value.as_float_f64().map_err(pdf_err)?;
        let new = mm * PT;
        if (i < 2 && new < old) || (i >= 2 && new > old) {
            *value = new.into();
        }
    }
    page.set("MediaBox", bounds);
    Ok(())
}
pub(super) fn assemble(pages: &[(&[u8], f64)]) -> Result<Vec<u8>, String> {
    if let [(one, 0.)] = pages {
        return Ok(one.to_vec());
    }
    let mut doc = Document::load_mem(pages[0].0).map_err(pdf_err)?;
    let mut refs = vec![doc.get_pages()[&1]];
    for (data, _) in &pages[1..] {
        let mut other = Document::load_mem(data).map_err(pdf_err)?;
        other.renumber_objects_with(doc.max_id + 1);
        refs.push(other.get_pages()[&1]);
        doc.max_id = doc.max_id.max(other.max_id);
        doc.objects.extend(other.objects);
    }
    let kids: Vec<_> = refs.iter().copied().map(Object::Reference).collect();
    let tree =
        doc.add_object(dictionary! {"Type"=>"Pages","Count"=>kids.len() as i64,"Kids"=>kids});
    doc.catalog_mut().map_err(pdf_err)?.set("Pages", tree);
    for (&id, &(_, extra)) in refs.iter().zip(pages) {
        let [x, y, r, t] = boxes(&doc, id, b"MediaBox")?;
        let d = doc.get_dictionary_mut(id).map_err(pdf_err)?;
        d.set("Parent", tree);
        if extra > 0. {
            media(d, [x - extra, y - extra, r + extra, t + extra])?;
        }
    }
    // Repeated pages often carry the same font program, image or ICC profile.
    // Equal payloads alone are insufficient: the stream dictionary must match too.
    let mut streams = std::collections::HashMap::new();
    let mut duplicates = std::collections::HashMap::new();
    for (&id, obj) in &doc.objects {
        if let Object::Stream(s) = obj {
            let (first, dict) = streams.entry(&s.content).or_insert((id, &s.dict));
            if id != *first && *dict == &s.dict {
                duplicates.insert(id, *first);
            }
        }
    }
    if !duplicates.is_empty() {
        doc.traverse_objects(|o| {
            if let Object::Reference(id) = o
                && let Some(&first) = duplicates.get(id)
            {
                *id = first;
            }
        });
    }
    doc.prune_objects();
    let mut bytes = vec![];
    doc.save_to(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

pub(super) fn verify(bytes: &[u8], expected: &[super::Page], print: bool) -> Result<(), String> {
    let source = graphics::pdf::Source::load(bytes)?;
    let doc = source.document();
    let pages = doc.get_pages();
    if pages.len() != expected.len() {
        return Err("unexpected PDF page count".into());
    }
    for (n, id) in pages {
        let intent = &expected[n as usize - 1];
        let size = intent.trim_mm;
        let [x, y, r, t] = boxes(doc, id, b"TrimBox")?;
        let [l, b, u, v] = boxes(doc, id, b"MediaBox")?;
        if x < l
            || y < b
            || r > u + 0.002
            || t > v + 0.002
            || (r - x - size[0]).abs() > 0.002
            || (t - y - size[1]).abs() > 0.002
            || doc.get_page_content(id).is_empty()
        {
            return Err(format!(
                "page {n} differs from the planned size or has no content"
            ));
        }
        if print {
            let [a, c, d, e] = boxes(doc, id, b"BleedBox")?;
            if a < l
                || c < b
                || d > u + 0.002
                || e > v + 0.002
                || a > x + 0.002
                || c > y + 0.002
                || d < r - 0.002
                || e < t - 0.002
            {
                return Err("invalid BleedBox".into());
            }
            let page = source.page(NonZeroUsize::new(n as usize).unwrap(), None)?;
            if intent.separated
                && crate::artwork::separations::pdf_inks(&page)
                    .is_ok_and(|inks| inks.into_iter().ne(intent.inks.iter().cloned()))
            {
                return Err(format!("separation mismatch on page {n}"));
            }
        }
    }
    Ok(())
}

/// Decode each reserved frame on the rendered page, never print its payload.
pub(super) fn codes(
    bytes: &[u8],
    media: [f64; 4],
    vars: &[Variable],
    record: Option<&crate::variable::Record>,
) -> Result<(), String> {
    if vars.is_empty() {
        return Ok(());
    }
    let fields = record.ok_or("missing --record")?.fields()?;
    let mut map = Map::for_page(media, 1)?;
    if map.pixels() <= 4_000_000 && map.width <= 4096 && map.height <= 4096 {
        map.width *= 2;
        map.height *= 2;
    }
    let rgba = textures::pixels(bytes.to_vec(), map, false)?;
    let [x, y, r, t] = media;
    let (w, h) = (usize::from(map.width), usize::from(map.height));
    for var in vars {
        let (a, b) = var.size_mm;
        let fail = || {
            format!(
                "variable code {} is clipped, unreadable or differs from its record",
                var.id
            )
        };
        let modules = var.modules.ok_or_else(fail)?;
        let stride = modules + 8;
        let pitch = a.min(b) / stride as f64;
        let point = |u: f64, v: f64| {
            let (px, py) = graphics::point(
                var.matrix_mm,
                (
                    (a - pitch * stride as f64) * 0.5 + u * pitch,
                    (b + pitch * stride as f64) * 0.5 - v * pitch,
                ),
            );
            let (i, j) = (
                ((px - x) / (r - x) * w as f64).floor(),
                ((t - py) / (t - y) * h as f64).floor(),
            );
            if i < 0. || j < 0. || i >= w as f64 || j >= h as f64 {
                return None;
            }
            let p = &rgba[4 * (j as usize * w + i as usize)..];
            Some(255 - ((255 - u32::from(p[1])) * u32::from(p[3]) / 255) as u8)
        };
        for i in 0..stride {
            for j in 0..stride {
                if (i.min(j) < 4 || i.max(j) >= stride - 4)
                    && point(i as f64 + 0.5, j as f64 + 0.5).is_none_or(|v| v < 224)
                {
                    return Err(fail());
                }
            }
        }
        let n = stride * 6;
        let mut image = rqrr::PreparedImage::prepare_from_greyscale(n, n, |i, j| {
            point((i as f64 + 0.5) / 6., (j as f64 + 0.5) / 6.).unwrap_or(255)
        });
        if !image.detect_grids().iter().any(|g| {
            g.decode()
                .is_ok_and(|(_, s)| fields.get(&var.field) == Some(&s))
        }) {
            return Err(fail());
        }
    }
    Ok(())
}
