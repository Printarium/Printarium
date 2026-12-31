//! A PM file declares inputs and independent projections of named PF groups.
mod parser;
pub use parser::parse;

use crate::ast::Span;
use crate::syntax::lexer::{Tag, Token, decode};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
};

pub const MANIFEST: &str = "Printarium.pm";

#[derive(Debug)]
pub struct Entry {
    pub key: String,
    pub file: PathBuf,
    pub(crate) file_span: Span,
    pub inputs: HashMap<String, String>,
}

pub const DECLARATIONS: &[&str] = &["entry", "typst", "profile", "export"];
pub const EXPORT_FIELDS: &[&str] = &["part", "take", "format", "files", "map", "bleed", "margin"];
pub const FORMATS: &[&str] = &["pdf", "x4", "mask-pdf", "glb"];
pub const CATEGORIES: &[&str] = &["all", "art", "marks", "paths", "masks", "frames"];
pub const MAP_FIELDS: &[&str] = &["layer", "spot", "process", "colorant"];

/// PM rows are physical lines, even in an incomplete editor buffer.
pub(crate) fn rows<'a>(
    source: &'a str,
    tokens: &'a [Token<'a>],
) -> impl DoubleEndedIterator<Item = &'a [Token<'a>]> {
    tokens.chunk_by(|a, b| !source[a.span.end..b.span.start].contains('\n'))
}

pub(crate) fn indent<'a>(source: &'a str, first: Token<'_>) -> &'a str {
    source[..first.span.start]
        .rsplit('\n')
        .next()
        .unwrap()
        .trim_start_matches('\u{feff}')
}

pub(crate) fn top(source: &str, first: Token<'_>) -> bool {
    indent(source, first).is_empty()
}

pub(crate) fn key(token: Token<'_>) -> String {
    if token.tag == Tag::String {
        decode(token.text)
    } else {
        token.text.into()
    }
}

pub(crate) fn role(source: &str, row: &[Token<'_>], index: usize) -> &'static str {
    match (top(source, row[0]), row[0].text, index) {
        (true, "entry", 1) => "entry",
        (true, "export", 3) if row[2].text == "from" => "entry",
        (true, "entry", 2) => "path",
        (true, "profile", 1) => "profile",
        (false, "format", 2) if row.get(1).is_some_and(|t| t.text == "x4") => "profile",
        (true, "export", 1) => "export",
        (true, "export", 5) if row[2].text == "from" && row[4].text == "." => "group",
        (_, _, 0) => "field",
        _ => "value",
    }
}

/// Keep a design key and its path component separate. A key may contain a
/// slash, but it can never create a subdirectory through `files item`.
pub(crate) fn component(key: &str) -> Result<String, String> {
    if key.contains(['/', '\\']) || crate::loader::folded(key) == ".prtm" {
        return Err(format!(
            "expected a single portable filename component: {key}"
        ));
    }
    let path = crate::loader::asset_path(std::path::Path::new("root"), key)?;
    Ok(path.to_string_lossy().into_owned())
}

#[derive(Debug, Default)]
pub struct Document {
    pub entries: Vec<Entry>,
    pub layouts: Vec<Layout>,
    pub profiles: BTreeMap<String, PathBuf>,
    pub exports: Vec<Export>,
}

#[derive(Debug)]
pub struct Layout {
    pub source: String,
    pub inputs: Vec<String>,
    pub fonts: Vec<String>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    Pdf,
    X4,
    MaskPdf,
    Glb,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Files {
    Group,
    Item,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Mapping {
    pub layer: Option<String>,
    pub spot: Option<String>,
    pub process: Option<String>,
    pub colorant: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Export {
    pub name: String,
    pub entry: String,
    pub group: String,
    pub part: Option<String>,
    pub take: BTreeSet<String>,
    pub files: Files,
    pub format: Format,
    pub profile: Option<String>,
    pub map: BTreeMap<String, Mapping>,
    pub bleed_mm: Option<f64>,
    pub margin_mm: Option<f64>,
    #[serde(skip)]
    pub span: Option<Span>,
}

impl Export {
    pub fn new(name: String, entry: String, group: String) -> Self {
        Self {
            name,
            entry,
            group,
            part: None,
            take: BTreeSet::from(["art".to_owned()]),
            files: Files::Group,
            format: Format::Pdf,
            profile: None,
            map: BTreeMap::new(),
            bleed_mm: None,
            margin_mm: None,
            span: None,
        }
    }
    pub fn artwork(&self) -> bool {
        self.take.contains("all") || self.take.contains("art")
    }
    pub fn matches(&self, geometry: &str, kind: &str) -> bool {
        self.take.contains("marks")
            || self.take.contains("all")
            || self.take.contains(geometry)
            || (!CATEGORIES.contains(&kind) && self.take.contains(kind))
    }
}
