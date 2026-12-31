//! A PM project owns input declarations. A standalone PF gets a single implicit entry.
use crate::{
    diagnostic::{self, Diagnostic},
    graphics::Resources,
    loader::{self, Assets},
    pm::{self, Entry, Export, MANIFEST},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

impl Entry {
    pub(crate) fn check_groups(
        &self,
        program: &loader::Program,
        exports: &[Export],
        file: &Path,
        source: &str,
    ) -> Result<(), Diagnostic> {
        let groups: HashSet<_> = program.group_names().collect();
        for spec in exports.iter().filter(|s| s.entry == self.key) {
            if !groups.contains(spec.group.as_str()) {
                return Err(diagnostic::format(
                    file,
                    source,
                    spec.span.unwrap_or(crate::ast::Span { start: 0, end: 0 }),
                    &format!("export {}: unknown group {}", spec.name, spec.group),
                ));
            }
        }
        Ok(())
    }
}

pub(crate) type Documents = Arc<std::sync::Mutex<HashMap<PathBuf, Document>>>;

pub struct Project {
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    pub exports: Vec<Export>,
    pub profiles: BTreeMap<String, PathBuf>,
    pub inputs: Vec<PathBuf>,
    pub source: PathBuf,
    text: String,
    documents: Documents,
}

impl Project {
    pub fn open(file: Option<PathBuf>) -> Result<Self, Diagnostic> {
        let path = file.unwrap_or_else(|| PathBuf::from(MANIFEST));
        let (root, file) = loader::entry_paths(&path, None)?;
        let source = root.join(&file);
        let mut text = String::new();
        let mut project = match file.extension().and_then(|s| s.to_str()) {
            Some("pf") => {
                let key = file
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or("invalid PF filename")?
                    .to_owned();
                let mut doc = pm::Document::default();
                doc.entries.push(Entry {
                    key,
                    file,
                    file_span: crate::ast::Span { start: 0, end: 0 },
                    inputs: HashMap::new(),
                });
                doc
            }
            Some("pm") => {
                let data = Assets::with_limit(&root, 1024 * 1024)?.read(&file)?;
                text = std::str::from_utf8(&data)
                    .map_err(|_| format!("{} must be UTF-8", file.display()))?
                    .to_owned();
                pm::parse(&file, &text)?
            }
            _ => return Err("expected a .pf or .pm project file".into()),
        };
        let mut names = loader::PathSet::default();
        for entry in &mut project.entries {
            names.record(&entry.file)?;
            entry.file = root.join(&entry.file);
        }
        for path in project.profiles.values() {
            names.record(path)?;
        }
        let mut documents = HashMap::new();
        for layout in project.layouts {
            let source = PathBuf::from(layout.source);
            let doc = Document {
                inputs: layout
                    .inputs
                    .iter()
                    .map(|s| loader::asset_path(Path::new(MANIFEST), s))
                    .collect::<Result<_, _>>()?,
                fonts: layout.fonts,
                pdf: None,
            };
            doc.validate(&source, &mut names)?;
            documents.insert(source, doc);
        }
        let mut inputs = vec![source.clone()];
        inputs.extend(names.paths.into_iter().map(|p| root.join(p)));
        Ok(Self {
            root,
            entries: project.entries,
            exports: project.exports,
            profiles: project.profiles,
            documents: Arc::new(documents.into()),
            inputs,
            source,
            text,
        })
    }

    pub fn export_error(&self, spec: &Export, message: &str) -> Diagnostic {
        let message = format!("export {}: {message}", spec.name);
        match spec.span {
            Some(span) => diagnostic::format(&self.source, &self.text, span, &message),
            None => message.into(),
        }
    }

    pub fn profile(&self, key: &str) -> Result<crate::press::Job, String> {
        let path = self
            .profiles
            .get(key)
            .ok_or_else(|| format!("unknown profile {key}"))?;
        let bytes = Assets::with_limit(&self.root, crate::icc::MAX_PROFILE)?.read(path)?;
        crate::press::Job::from_bytes(bytes)
    }

    pub fn check(&self, entry: &Entry, program: &loader::Program) -> Result<(), Diagnostic> {
        crate::check::with_bindings(program, &entry.inputs)?;
        entry.check_groups(program, &self.exports, &self.source, &self.text)
    }

    pub fn prepare(
        &self,
        entry: &Entry,
        program: &loader::Program,
        record: Option<&crate::variable::Record>,
    ) -> Result<crate::eval::Prepared, Diagnostic> {
        let mut resources = Resources::new(&program.root)?;
        resources.documents = Arc::clone(&self.documents);
        crate::eval::prepare_with(program, resources, record, &entry.inputs)
    }
}

#[derive(Default)]
pub(crate) struct Document {
    inputs: Vec<PathBuf>,
    fonts: Vec<String>,
    pub(crate) pdf: Option<crate::graphics::pdf::Source>,
}

impl Document {
    fn validate(&self, source: &Path, names: &mut loader::PathSet) -> Result<(), String> {
        let mut seen = HashSet::new();
        for p in std::iter::once(source).chain(self.inputs.iter().map(PathBuf::as_path)) {
            names.record(p)?;
            if !seen.insert(p) {
                return Err(format!("duplicate Typst input {}", p.display()));
            }
        }
        let mut fonts = HashSet::new();
        for font in &self.fonts {
            let name = loader::asset_path(Path::new(MANIFEST), font)?;
            if font.contains('/')
                || !matches!(
                    name.extension().and_then(|s| s.to_str()),
                    Some("ttf" | "otf" | "ttc" | "otc")
                )
                || !fonts.insert(loader::folded(font))
            {
                return Err(format!("invalid or duplicate font filename: {font}"));
            }
        }
        Ok(())
    }

    #[cfg(feature = "typeset")]
    pub(crate) fn read(
        &self,
        source: &Path,
        assets: &mut Assets,
        layouts: &mut crate::typeset_job::Layouts,
    ) -> Result<crate::graphics::pdf::Source, String> {
        let mut fonts = Vec::new();
        if !self.fonts.is_empty() {
            let mut root = std::env::var_os("PRINTARIUM_FONTS").map(PathBuf::from);
            if cfg!(windows) && root.is_none() {
                root = std::env::var_os("WINDIR").map(|d| PathBuf::from(d).join("Fonts"));
            }
            let root = root
                .filter(|p| p.is_absolute())
                .ok_or("set PRINTARIUM_FONTS to the absolute path of the font directory")?;
            let mut files = Assets::with_limit(&root, 64 * 1024 * 1024)?;
            for name in &self.fonts {
                fonts.push(serde_bytes::ByteBuf::from(
                    files.read(Path::new(name))?.to_vec(),
                ));
            }
        }
        let bytes = layouts.document(source, &self.inputs, assets, fonts)?;
        crate::graphics::pdf::Source::typeset(&bytes)
    }
}
