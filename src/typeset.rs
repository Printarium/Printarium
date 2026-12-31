//! Self-contained Typst jobs. No filesystem, host font discovery, packages or clock.
use super::typeset_job::{Job, Output};
use serde_bytes::ByteBuf;
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};
use typst::diag::{FileError, FileResult, SourceDiagnostic};
use typst::foundations::{Binding, Bytes, Datetime, Duration, Smart, Value};
use typst::layout::{Abs, Margin, PageElem, Rel, Sides};
use typst::syntax::{DiagSpan, FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World, WorldExt};
use typst_layout::PagedDocument;
use unicode_normalization::{UnicodeNormalization, is_nfc};

mod inspect;
#[cfg(test)]
mod tests;

const NM_PER_INCH: f64 = 25_400_000.0;
const FACES: [&[u8]; 3] = [
    include_bytes!(concat!(env!("OUT_DIR"), "/LibertinusSerif-Regular.otf")),
    include_bytes!(concat!(env!("OUT_DIR"), "/LibertinusSerif-Bold.otf")),
    include_bytes!(concat!(env!("OUT_DIR"), "/NewCMMath-Regular.otf")),
];

static FONTS: LazyLock<Vec<Font>> = LazyLock::new(|| {
    FACES
        .into_iter()
        .filter_map(|bytes| Font::new(Bytes::new(bytes), 0))
        .collect()
});

struct Input<'a> {
    data: &'a [u8],
    bytes: OnceLock<Bytes>,
    source: OnceLock<Source>,
}

struct Snapshot<'a> {
    main: FileId,
    files: HashMap<&'a str, Input<'a>>,
    library: LazyHash<Library>,
    fonts: Vec<Font>,
    book: LazyHash<FontBook>,
}

fn virtual_path(file: &str) -> Result<VirtualPath, String> {
    let path = VirtualPath::new(file).map_err(|_| format!("invalid Typst path {file}"))?;
    if path.is_root() || path.get_without_slash() != file || !is_nfc(file) {
        return Err(format!(
            "expected a normalized path relative to the Typst input root, got {file}"
        ));
    }
    // The host passes normalized names relative to the read root.
    crate::loader::asset_path(std::path::Path::new("main.pf"), file)?;
    Ok(path)
}

impl<'a> Snapshot<'a> {
    fn new(job: &'a Job, document_fonts: Option<Vec<ByteBuf>>) -> Result<Self, String> {
        if FONTS.len() != FACES.len() {
            return Err("incomplete set of built-in Typst fonts".into());
        }
        let path = virtual_path(&job.file)?;
        if path.extension() != Some("typ") {
            return Err("Typst main file must use the .typ extension".into());
        }
        let main = RootedPath::new(VirtualRoot::Project, path).intern();
        let mut files = HashMap::new();
        // Defer copies, parsing, and Typst's finite FileId allocation until
        // a snapshot entry is actually referenced.
        for (name, data) in &job.inputs {
            virtual_path(name)?;
            files.insert(
                name.as_str(),
                Input {
                    data,
                    bytes: OnceLock::new(),
                    source: OnceLock::new(),
                },
            );
        }
        if !files.contains_key(job.file.as_str()) {
            return Err(format!(
                "missing Typst main file {} in the input snapshot",
                job.file
            ));
        }

        let params = job
            .params
            .iter()
            .map(|(k, v)| (k.as_str().into(), Value::Str(v.as_str().into())))
            .collect();
        let mut lib = Library::builder().with_inputs(params).build();
        // Both ordinary lookup and std.foo must use the restricted scope.
        // This also covers eval, aliases and plugins supplied as in-memory bytes.
        let scope = lib.global.scope_mut();
        for (name, binding) in std::mem::take(scope).iter() {
            if name != "plugin" && (name != "page" || document_fonts.is_some()) {
                scope.bind(name.clone(), binding.clone());
            }
        }
        lib.std = Binding::detached(lib.global.clone());

        let mut fonts = Vec::new();
        if let Some(buffers) = document_fonts {
            for (index, buffer) in buffers.into_iter().enumerate() {
                let before = fonts.len();
                fonts.extend(Font::iter(Bytes::new(buffer.into_vec())));
                if fonts.len() == before {
                    return Err(format!("could not parse Typst font file {}", index + 1));
                }
            }
        } else {
            Self::fragment(&mut lib, job.size)?;
        }
        fonts.extend(FONTS.iter().cloned());
        Ok(Self {
            main,
            files,
            library: LazyHash::new(lib),
            book: LazyHash::new(FontBook::from_fonts(fonts.iter())),
            fonts,
        })
    }

    fn fragment(lib: &mut Library, size: Option<(i64, i64)>) -> Result<(), String> {
        // Set the container natively so there is no wrapper file to import or
        // rewrite and relative imports retain the fragment's original directory.
        let axis = |nm: i64| Smart::Custom(Abs::pt(nm as f64 * 72.0 / NM_PER_INCH).into());
        let (width, height) = match size {
            Some((w, h)) if w > 0 && h > 0 => (axis(w), axis(h)),
            Some(_) => return Err("fixed Typst frame dimensions must be positive".into()),
            None => (Smart::Auto, Smart::Auto),
        };
        lib.styles.set(PageElem::width, width);
        lib.styles.set(PageElem::height, height);
        lib.styles.set(
            PageElem::margin,
            Smart::Custom(Margin::splat(Some(Smart::Custom(Rel::zero())))),
        );
        lib.styles
            .set(PageElem::bleed, Margin::splat(Some(Rel::zero())));
        lib.styles.set(PageElem::fill, Smart::Custom(None));
        Ok(())
    }

    fn input(&self, id: FileId) -> FileResult<&Input<'a>> {
        if !matches!(id.root(), VirtualRoot::Project) {
            return Err(FileError::Other(Some(
                "external Typst packages are disabled".into(),
            )));
        }
        let name: String = id.vpath().get_without_slash().nfc().collect();
        self.files
            .get(name.as_str())
            .ok_or_else(|| FileError::Other(Some(format!("undeclared Typst input {name}").into())))
    }

    fn location(&self, span: impl Into<DiagSpan>) -> String {
        let span = span.into();
        let id = span.id().unwrap_or(self.main);
        let path = id.vpath().get_without_slash();
        if let Some(range) = self.range(span)
            && let Ok(file) = self.source(id)
            && let Some((line, col)) = file.lines().byte_to_line_column(range.start)
        {
            return format!("{path}:{}:{}", line + 1, col + 1);
        }
        path.to_owned()
    }

    fn error(&self, errors: &[SourceDiagnostic]) -> String {
        let Some(err) = errors.first() else {
            return "Typst layout failed".into();
        };
        format!(
            "{}: Typst layout failed: {}",
            self.location(err.span),
            err.message
        )
    }
}

impl World for Snapshot<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }
    fn main(&self) -> FileId {
        self.main
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.get(index).cloned()
    }
    fn today(&self, _: Option<Duration>) -> Option<Datetime> {
        None
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        let input = self.input(id)?;
        Ok(input
            .bytes
            .get_or_init(|| Bytes::new(input.data.to_owned()))
            .clone())
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        let input = self.input(id)?;
        if let Some(source) = input.source.get() {
            return Ok(source.clone());
        }
        let text = std::str::from_utf8(input.data).map_err(|_| FileError::InvalidUtf8)?;
        Ok(input
            .source
            .get_or_init(|| Source::new(id, text.to_owned()))
            .clone())
    }
}

fn nm(length: Abs) -> Result<i64, String> {
    let value = (length.to_pt() * NM_PER_INCH / 72.0).round_ties_even();
    if !((i64::MIN as f64)..-(i64::MIN as f64)).contains(&value) {
        return Err("Typst measurement out of range in nanometers".into());
    }
    Ok(value as i64)
}

fn compile(world: &Snapshot) -> Result<PagedDocument, String> {
    let result = typst::compile::<PagedDocument>(world);
    let doc = result.output.map_err(|errors| world.error(&errors))?;
    // Typst 0.15 reports these as untyped warnings even though using the
    // fallback or last, unstable layout could change the PF cutting geometry.
    if let Some(warning) = result.warnings.iter().rfind(|w| {
        ["font", "glyph", "did not converge", "did not stabilize"]
            .iter()
            .any(|issue| w.message.contains(issue))
    }) {
        return Err(world.error(std::slice::from_ref(warning)));
    }
    Ok(doc)
}

fn export(world: &Snapshot, doc: &PagedDocument) -> Result<Vec<u8>, String> {
    typst_pdf::pdf(doc, &Default::default()).map_err(|errors| world.error(&errors))
}

/// Independent pages own their geometry and share one font book and file snapshot.
pub(crate) fn document(job: &Job, fonts: Vec<ByteBuf>) -> Result<Vec<u8>, String> {
    let world = Snapshot::new(job, Some(fonts))?;
    let doc = compile(&world)?;
    for page in doc.pages() {
        inspect::baseline(&world, page)?;
    }
    export(&world, &doc)
}

/// Compile and export the very same layout, preserving fonts and spot colors.
pub fn layout(job: &Job) -> Result<Output, String> {
    let world = Snapshot::new(job, None)?;
    let doc = compile(&world)?;
    // The host labels the fragment. Only source diagnostics need a more specific span.
    let [page] = doc.pages() else {
        return Err(format!(
            "expected one page from a Typst fragment, got {} pages",
            doc.pages().len()
        ));
    };
    let (width, height) = (nm(page.frame.width())?, nm(page.frame.height())?);
    if width <= 0 || height <= 0 {
        return Err("Typst layout dimensions must be positive".into());
    }
    if job.size.is_some_and(|fixed| fixed != (width, height))
        || page.bleed != Sides::splat(Abs::zero())
        || page.fill_or_transparent().is_some()
    {
        return Err("fragment changed the Typst page settings".into());
    }
    let baseline = inspect::baseline(&world, page)?;
    let pdf = export(&world, &doc)?;
    Ok(Output {
        width,
        height,
        baseline,
        pdf,
    })
}
