//! Render the encoded pages, including the selected technical layers and the
//! final media boxes. This is a screen preview, not an ICC soft proof.
use super::{
    Body, Plan,
    pdf::{boxes, pdf_err},
    plan::{Metadata, ProofPage},
};
use crate::pm::Format;
use crate::textures::{self, Map};
use hayro::{RenderCache, RenderSettings, hayro_interpret::InterpreterSettings, hayro_syntax::Pdf};
use serde_json::json;
use std::sync::Arc;

impl Plan {
    pub(super) fn proof(&mut self) -> Result<(), String> {
        let mut remaining = textures::PIXEL_BUDGET;
        let settings = InterpreterSettings {
            font_resolver: Arc::new(|_| None),
            render_annotations: false,
            ..Default::default()
        };
        for artifact in std::mem::take(&mut self.files) {
            let Metadata::Export {
                entry,
                export,
                format: Format::Pdf | Format::X4 | Format::MaskPdf,
                ..
            } = &artifact.meta
            else {
                return Err("export proof needs a PDF export".into());
            };
            let source = &artifact.path;
            let base = source
                .strip_suffix(".pdf")
                .ok_or("invalid PDF export path")?;
            let data = artifact.report(self.dry_run);
            let Body::Ready(bytes) = artifact.body else {
                return Err("export proof needs a complete record".into());
            };
            let doc = lopdf::Document::load_mem(&bytes).map_err(pdf_err)?;
            let pages = doc.get_pages();
            let rendered = Pdf::new(bytes).map_err(|e| format!("cannot read export: {e:?}"))?;
            if rendered.pages().len() != pages.len() {
                return Err("preview page count mismatch".into());
            }
            let cache = RenderCache::new();
            for ((n, id), page) in pages.iter().zip(rendered.pages().iter()) {
                let map = Map::for_page(boxes(&doc, *id, b"MediaBox")?, pages.len() as u64)?;
                remaining = remaining
                    .checked_sub(map.pixels())
                    .ok_or("export preview exceeds pixel budget")?;
                let (w, h) = page.render_dimensions();
                let opts = RenderSettings {
                    x_scale: f32::from(map.width) / w,
                    y_scale: f32::from(map.height) / h,
                    width: Some(map.width),
                    height: Some(map.height),
                    ..Default::default()
                };
                let pixels = hayro::render(page, &cache, &settings, &opts)
                    .take_unpremultiplied()
                    .into_iter()
                    .flat_map(|p| [p.r, p.g, p.b, p.a])
                    .collect::<Vec<_>>();
                let png = textures::encode(&pixels, map, false)?;
                let path = format!("{base}-{n:03}.png");
                let proof = ProofPage {
                    export: export.clone(),
                    source: source.clone(),
                    source_page: *n,
                };
                self.review_file(entry, "proof", path, png, Some(proof));
            }
            self.views
                .push(json!({"entry":entry,"export":export,"view":"proof","data":data}));
        }
        Ok(())
    }
}
