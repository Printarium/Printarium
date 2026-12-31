use super::{PageBoxes, density, pdf, raster, svg};
use crate::ir::{Art, Artwork, Graphic, Layer, Point};
use crate::loader::Assets;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::{num::NonZeroUsize, path::Path, sync::Arc};

#[derive(Debug)]
pub enum Content {
    Svg(Box<svg::Svg>),
    Raster(Box<raster::Raster>),
    Pdf(Box<pdf::Pdf>),
}

pub struct Resolved {
    pub content: Content,
    pub baseline: Option<i64>,
}
impl Resolved {
    fn boxes(&self) -> PageBoxes {
        match &self.content {
            Content::Svg(v) => PageBoxes::plain(v.size),
            Content::Raster(v) => PageBoxes::plain(v.size),
            Content::Pdf(v) => v.boxes,
        }
    }
    pub fn size(&self) -> Point {
        self.boxes().size
    }
    pub fn bounds(&self) -> (Point, Point) {
        self.boxes().bounds
    }
    pub fn bleed(&self) -> (Point, Point) {
        self.boxes().bleed
    }
    pub fn embed(&self, dst: &mut lopdf::Document) -> Result<lopdf::ObjectId, String> {
        match &self.content {
            Content::Svg(v) => v.embed(dst),
            Content::Raster(v) => v.embed(dst),
            Content::Pdf(v) => v.embed(dst),
        }
    }
}

/// The evaluator and all consumers share this job's immutable byte snapshots.
/// Keys include size, page, parameters and declared Typst dependencies.
pub struct Resources {
    assets: Assets,
    pub(crate) documents: crate::project::Documents,
    remaining_graphics: usize,
    remaining_pdf: usize,
    cache: HashMap<Arc<Graphic>, Resolved>,
    #[cfg(feature = "typeset")]
    layouts: crate::typeset_job::Layouts,
    pixel_budget: u64,
}

fn source_error(file: &Path, e: String) -> String {
    let prefix = format!("{}:", file.display());
    if e.starts_with(&prefix) {
        e
    } else {
        format!("{prefix} {e}")
    }
}

impl Resources {
    pub fn new(root: &Path) -> Result<Self, String> {
        Ok(Self {
            assets: Assets::new(root)?,
            documents: Arc::default(),
            remaining_graphics: 512,
            remaining_pdf: 512 * 1024 * 1024,
            cache: HashMap::new(),
            #[cfg(feature = "typeset")]
            layouts: crate::typeset_job::Layouts::new()?,
            pixel_budget: 128_000_000,
        })
    }

    /// Library hosts select the trusted prtm executable. PF source cannot change it.
    #[cfg(feature = "typeset")]
    pub fn with_typesetter(mut self, executable: std::path::PathBuf) -> Self {
        self.layouts.executable = executable;
        self
    }

    fn source(&mut self, file: &Path) -> Result<pdf::Source, String> {
        // Entries sharing a project see one immutable snapshot, including undeclared documents.
        let mut documents = self
            .documents
            .lock()
            .map_err(|_| "document cache unavailable")?;
        let doc = documents.entry(file.to_owned()).or_default();
        if let Some(pdf) = &doc.pdf {
            return Ok(pdf.clone());
        }
        let pdf = match file.extension().and_then(|s| s.to_str()) {
            Some("pdf") => pdf::Source::load(&self.assets.read(file)?)?,
            #[cfg(feature = "typeset")]
            Some("typ") => doc.read(file, &mut self.assets, &mut self.layouts)?,
            #[cfg(not(feature = "typeset"))]
            Some("typ") => return Err("build prtm with --features typeset to use Typst".into()),
            _ => return Err("art.pages requires a .pdf or .typ document".into()),
        };
        doc.pdf = Some(pdf.clone());
        Ok(pdf)
    }

    /// Enumerate handles. A page's streams are read only when its drawing is used.
    pub fn pages(&mut self, file: &Path) -> Result<Vec<Arc<Graphic>>, String> {
        let count = self.source(file).map_err(|e| source_error(file, e))?.len();
        Ok((1..=count)
            .map(|n| {
                Arc::new(Graphic {
                    file: file.to_owned(),
                    size: None,
                    art: Art::Pdf {
                        page: NonZeroUsize::new(n).unwrap(),
                    },
                })
            })
            .collect())
    }

    pub fn page_boxes(&mut self, g: &Arc<Graphic>) -> Result<PageBoxes, String> {
        if let Art::Pdf { page } = g.art {
            return self
                .source(&g.file)?
                .boxes(page)
                .map_err(|e| format!("{} page {page}: {e}", g.file.display()));
        }
        Ok(self.resolve(g)?.boxes())
    }

    /// Only an intact page at its own trim origin transfers its production boxes.
    pub(crate) fn source_boxes(
        &self,
        layers: &[Arc<Layer>],
        paper: (Point, Point),
    ) -> Option<PageBoxes> {
        let [layer] = layers else { return None };
        let Layer::Resource(g) = layer.as_ref() else {
            return None;
        };
        let Content::Pdf(page) = &self.get(g).ok()?.content else {
            return None;
        };
        (paper == ((0, 0), page.boxes.size)).then_some(page.boxes)
    }

    fn decode(&mut self, g: &Arc<Graphic>) -> Result<Resolved, String> {
        if !matches!(g.art, Art::Pdf { .. }) {
            self.remaining_graphics = self
                .remaining_graphics
                .checked_sub(1)
                .ok_or("job exceeds the graphic count limit")?;
        }
        let content = match &g.art {
            Art::Variable { id, field, .. } => {
                return Err(format!(
                    "variable code {id} requires a bound record for field {field}. Supply --record FILE"
                ));
            }
            Art::Svg => Content::Svg(Box::new(svg::parse(&self.assets.read(&g.file)?, g.size)?)),
            Art::Raster => {
                let img = raster::parse(&self.assets.read(&g.file)?, g.size)?;
                self.pixel_budget = self
                    .pixel_budget
                    .checked_sub(u64::from(img.pixels.0) * u64::from(img.pixels.1))
                    .ok_or("job exceeds the pixel budget")?;
                Content::Raster(Box::new(img))
            }
            Art::Pdf { page } => {
                let page = self
                    .source(&g.file)?
                    .page(*page, None)
                    .map_err(|e| format!("page {page}: {e}"))?;
                self.remaining_pdf = self
                    .remaining_pdf
                    .checked_sub(page.cost())
                    .ok_or("PDF page cache exceeds the size limit")?;
                Content::Pdf(Box::new(page))
            }
            #[cfg(feature = "typeset")]
            Art::Typst { params, inputs } => {
                let output = self
                    .layouts
                    .run(&g.file, g.size, params, inputs, &mut self.assets)?;
                let page = pdf::single(&output.pdf, Some((output.width, output.height)))?;
                return Ok(Resolved {
                    content: Content::Pdf(Box::new(page)),
                    baseline: output.baseline,
                });
            }
            #[cfg(not(feature = "typeset"))]
            Art::Typst { .. } => {
                return Err("build prtm with --features typeset to use Typst".into());
            }
        };
        Ok(Resolved {
            content,
            baseline: None,
        })
    }
    pub fn resolve(&mut self, g: &Arc<Graphic>) -> Result<&Resolved, String> {
        if !self.cache.contains_key(g) {
            let asset = self.decode(g).map_err(|e| match g.art {
                Art::Variable { .. } => e,
                _ => source_error(&g.file, e),
            })?;
            self.cache.insert(g.clone(), asset);
        }
        Ok(&self.cache[g])
    }
    pub fn get(&self, g: &Graphic) -> Result<&Resolved, String> {
        self.cache
            .get(g)
            .ok_or_else(|| format!("graphic {} has not been preflighted", g.file.display()))
    }
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.assets.paths()
    }

    /// Each side has a separate ink registry. The cache is job-wide; the
    /// transforms and sampling density are deliberately per occurrence.
    pub fn inspect(&mut self, artwork: &Artwork) -> Result<Inspection, String> {
        let mut registry = crate::plates::validate(artwork)?;
        let mut placements = Vec::with_capacity(registry.placements.len());
        let mut rasters = Vec::new();
        for (id, (m, g)) in std::mem::take(&mut registry.placements)
            .into_iter()
            .enumerate()
        {
            let item = self.resolve(g)?;
            let mut info = json!({"id":id,"channel":"ink","matrix_mm":m,"size_nm":item.size(),
                "source":g.file.to_string_lossy().replace('\\',"/")});
            match &item.content {
                Content::Raster(img) => {
                    let ppi = density(img.size, img.pixels, m)?;
                    rasters.push(RasterCheck {
                        id,
                        ppi,
                        untagged: img.untagged(),
                    });
                    let icc = img.icc.as_ref().map(|b| format!("{:x}", Sha256::digest(b)));
                    info["kind"] = json!("raster");
                    info["source_sha256"] = json!(
                        img.source_digest
                            .iter()
                            .map(|v| format!("{v:02x}"))
                            .collect::<String>()
                    );
                    info["pixels"] = json!(img.pixels);
                    info["minimum_ppi"] = json!(ppi);
                    info["icc_sha256"] = json!(icc);
                    if img.untagged() {
                        info["source_profile"] = json!("No embedded ICC profile");
                    }
                }
                Content::Pdf(page) => {
                    let typst = matches!(g.art, Art::Typst { .. })
                        || g.file.extension().is_some_and(|ext| ext == "typ");
                    if let Art::Pdf { page } = g.art {
                        info["source_page"] = json!(page);
                        info["bounds_nm"] = json!(item.bounds());
                        info["bleed_nm"] = json!(item.bleed());
                    }
                    info["kind"] = json!(if typst { "typst" } else { "pdf" });
                    info["nested_image_check"] = json!(crate::preflight::Status::Unverified.code());
                    if typst {
                        info["transformed_overflow"] =
                            json!(crate::preflight::Status::Unverified.code());
                    }
                    for ink in &page.spots {
                        registry.register(
                            ink,
                            &format!("{} {:?}", g.file.display(), g.art),
                            true,
                        )?;
                    }
                }
                Content::Svg(_) => info["kind"] = json!("svg"),
            }
            placements.push(info);
        }
        Ok(Inspection {
            placements,
            inks: registry.names(),
            rasters,
        })
    }
}

#[derive(Debug)]
pub struct Inspection {
    pub placements: Vec<Value>,
    pub inks: Vec<String>,
    pub(crate) rasters: Vec<RasterCheck>,
}

#[derive(Debug)]
pub(crate) struct RasterCheck {
    pub id: usize,
    pub ppi: f64,
    pub untagged: bool,
}
