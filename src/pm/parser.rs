use super::*;
use crate::{
    ast::Error,
    diagnostic::{Diagnostic, DiagnosticKind as Issue},
    loader,
    syntax::lexer::{self, Tag, Token},
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

type Result<T> = std::result::Result<T, Error>;

pub fn parse(path: &Path, text: &str) -> std::result::Result<Document, Diagnostic> {
    let report = |e: Error| e.locate(path, text);
    if text.len() > 1024 * 1024 {
        return Err(report(Error {
            kind: None,
            span: Span { start: 0, end: 0 },
            message: "PM input exceeds 1 MiB".into(),
        }));
    }
    let tokens = lexer::marks(text).map_err(report)?;
    document(text, &tokens).map_err(report)
}

fn bad(t: Token<'_>, message: impl Into<String>) -> Error {
    Error {
        kind: None,
        span: t.span,
        message: message.into(),
    }
}

fn spelling(t: Token<'_>, message: impl Into<String>) -> Error {
    bad(t, message).with_kind(Issue::PmName)
}

struct Row<'a> {
    tokens: &'a [Token<'a>],
    index: usize,
}

impl<'a> Row<'a> {
    fn current(&self) -> Token<'a> {
        self.tokens.get(self.index).copied().unwrap_or_else(|| {
            let end = self.tokens.last().unwrap().span.end;
            Token {
                tag: Tag::Eof,
                text: "",
                span: Span { start: end, end },
            }
        })
    }
    fn take(&mut self, s: &str) -> bool {
        let take = self.current().text == s;
        self.index += usize::from(take);
        take
    }
    fn expect(&mut self, s: &str) -> Result<()> {
        if self.take(s) {
            Ok(())
        } else {
            let error = bad(self.current(), format!("expected '{s}'"));
            Err(match s {
                "from" => error.with_kind(Issue::PmName),
                "]" => error.with_kind(Issue::Delimiter),
                _ => error,
            })
        }
    }
    fn word(&mut self) -> Result<&'a str> {
        let t = self.current();
        if t.tag != Tag::Name {
            return Err(bad(t, "expected a PM identifier"));
        }
        self.index += 1;
        Ok(t.text)
    }
    fn key(&mut self, quoted: bool) -> Result<String> {
        let t = self.current();
        let name = match t.tag {
            Tag::Name if !quoted => t.text.into(),
            Tag::String => lexer::decode(t.text),
            _ => {
                return Err(bad(
                    t,
                    if quoted {
                        "expected a quoted string"
                    } else {
                        "expected a name"
                    },
                ));
            }
        };
        if name.is_empty() || name.trim() != name || name.chars().any(char::is_control) {
            return Err(bad(
                t,
                "invalid empty name, control character or surrounding whitespace",
            ));
        }
        self.index += 1;
        Ok(name)
    }
    fn path(&mut self, extension: Option<&str>) -> Result<String> {
        let t = self.current();
        let s = self.key(true)?;
        let p = loader::asset_path(Path::new(MANIFEST), &s).map_err(|e| bad(t, e))?;
        if let Some(ext) = extension
            && p.extension().is_none_or(|e| e != ext)
        {
            return Err(bad(t, format!("expected a .{ext} file")));
        }
        Ok(p.to_string_lossy().replace('\\', "/"))
    }

    fn list(&mut self) -> Result<Vec<String>> {
        self.expect("[")?;
        let mut values = vec![];
        let mut seen = HashSet::new();
        while !self.take("]") {
            let t = self.current();
            let name = self.key(true)?;
            if !seen.insert(name.clone()) {
                return Err(bad(t, format!("duplicate list item {name}")));
            }
            values.push(name);
            if !self.take(",") {
                self.expect("]")?;
                break;
            }
        }
        Ok(values)
    }

    fn option(&mut self, export: &mut Pending<'a>, site: Token<'a>) -> Result<()> {
        let field = site.text;
        export.options.push(site);
        let spec = &mut export.spec;
        let t = self.current();
        match field {
            "part" => spec.part = Some(self.key(false)?),
            "take" => {
                spec.take.clear();
                loop {
                    let at = self.current();
                    let k = self.key(false)?;
                    if !spec.take.insert(k.clone()) {
                        return Err(bad(at, format!("duplicate take key {k}")));
                    }
                    if self.index == self.tokens.len() {
                        break;
                    }
                }
            }
            "format" => {
                spec.format = match self.word()? {
                    "pdf" => Format::Pdf,
                    "x4" => {
                        export.profile = Some(self.current());
                        spec.profile = Some(self.key(false)?);
                        Format::X4
                    }
                    "mask-pdf" => Format::MaskPdf,
                    "glb" => Format::Glb,
                    _ => {
                        return Err(spelling(
                            t,
                            format!("expected format {}", FORMATS.join(", ")),
                        ));
                    }
                }
            }
            "files" => {
                spec.files = match self.word()? {
                    "group" => Files::Group,
                    "item" => Files::Item,
                    _ => return Err(spelling(t, "expected files group or item")),
                }
            }
            "bleed" | "margin" => {
                if t.tag != Tag::Number {
                    return Err(bad(t, "expected a nonnegative length"));
                }
                let Some(crate::units::Quantity::Length(n)) =
                    crate::units::quantity(t.text).map_err(|e| bad(t, e))?
                else {
                    return Err(bad(t, "expected Length").with_kind(Issue::Length));
                };
                if n < 0 {
                    return Err(bad(t, "expected a nonnegative length"));
                }
                self.index += 1;
                let length = Some(n as f64 / 1e6);
                if field == "bleed" {
                    spec.bleed_mm = length;
                } else {
                    spec.margin_mm = length;
                }
            }
            "map" => {
                let kind = self.key(false)?;
                let mapping = spec.map.entry(kind).or_default();
                loop {
                    let at = self.current();
                    let slot = match self.word()? {
                        "layer" => &mut mapping.layer,
                        "spot" => &mut mapping.spot,
                        "process" => &mut mapping.process,
                        "colorant" => &mut mapping.colorant,
                        _ => {
                            return Err(spelling(
                                at,
                                format!("expected {}", MAP_FIELDS.join(", ")),
                            ));
                        }
                    };
                    if slot.is_some() {
                        return Err(bad(at, format!("duplicate mapping for {}", at.text)));
                    }
                    let site = self.current();
                    let value = self.key(true)?;
                    if at.text == "process"
                        && !crate::process::PROCESS_NAMES.contains(&value.as_str())
                    {
                        return Err(bad(site, format!("unknown ISO 19593-1 process {value}")));
                    }
                    *slot = Some(value);
                    if self.index == self.tokens.len() {
                        break;
                    }
                }
            }
            _ => return Err(spelling(site, format!("unknown export option {field}"))),
        }
        Ok(())
    }
}

/// Keep source sites with the export until forward references are resolved.
struct Pending<'a> {
    spec: Export,
    entry: Token<'a>,
    profile: Option<Token<'a>>,
    options: Vec<Token<'a>>,
}

impl Pending<'_> {
    fn finish(
        self,
        entries: &HashSet<String>,
        profiles: &BTreeMap<String, std::path::PathBuf>,
    ) -> Result<Export> {
        let spec = self.spec;
        if !entries.contains(&spec.entry) {
            return Err(spelling(
                self.entry,
                format!("unknown entry {}", spec.entry),
            ));
        }
        if let (Some(key), Some(site)) = (&spec.profile, self.profile)
            && !profiles.contains_key(key)
        {
            return Err(spelling(site, format!("unknown profile {key}")));
        }
        let option = |name| self.options.iter().copied().find(|t| t.text == name);
        if spec.format == Format::Glb
            && let Some(&field) = self.options.iter().find(|t| t.text != "format")
        {
            return Err(bad(
                field,
                "glb requires a complete group without PDF options",
            ));
        }
        if spec.format == Format::MaskPdf
            && (!spec.map.is_empty()
                || spec
                    .take
                    .iter()
                    .any(|k| CATEGORIES.contains(&k.as_str()) && k != "masks"))
        {
            let field = option("map")
                .or_else(|| option("take"))
                .or_else(|| option("format"))
                .unwrap();
            return Err(bad(field, "mask-pdf requires only masks without mappings"));
        }
        if !spec.artwork()
            && let Some(site) = option("bleed")
        {
            return Err(bad(site, "bleed requires artwork"));
        }
        Ok(spec)
    }
}

fn document(text: &str, tokens: &[Token<'_>]) -> Result<Document> {
    let mut doc = Document::default();
    let mut entries = HashSet::new();
    let mut layouts = HashSet::new();
    let mut outputs = HashSet::new();
    let mut options = HashSet::new();
    let mut exports = vec![];
    let mut block = "";
    let mut indentation = None;
    let (eof, words) = tokens.split_last().unwrap();
    for tokens in rows(text, words) {
        let t = tokens[0];
        let mut row = Row { tokens, index: 0 };
        let pad = indent(text, t);
        let field = row.word()?;
        if pad.is_empty() {
            block = field;
            indentation = None;
            options.clear();
            let at = row.current();
            match field {
                "entry" => {
                    let key = row.key(false)?;
                    if !entries.insert(key.clone()) {
                        return Err(bad(at, format!("duplicate entry {key}")));
                    }
                    doc.entries.push(Entry {
                        key,
                        file_span: row.current().span,
                        file: row.path(Some("pf"))?.into(),
                        inputs: HashMap::new(),
                    });
                }
                "profile" => {
                    let key = row.key(false)?;
                    if doc
                        .profiles
                        .insert(key.clone(), row.path(None)?.into())
                        .is_some()
                    {
                        return Err(bad(at, format!("duplicate profile {key}")));
                    }
                }
                "typst" => {
                    let source = row.path(Some("typ"))?;
                    if !layouts.insert(source.clone()) {
                        return Err(bad(at, format!("duplicate Typst document {source}")));
                    }
                    doc.layouts.push(Layout {
                        source,
                        inputs: vec![],
                        fonts: vec![],
                    });
                }
                "export" => {
                    let name = row.key(false)?;
                    component(&name).map_err(|e| bad(at, e))?;
                    if !outputs.insert(name.clone()) {
                        return Err(bad(at, format!("duplicate export {name}")));
                    }
                    row.expect("from")?;
                    let entry_at = row.current();
                    let entry = row.key(false)?;
                    row.expect(".")?;
                    let group = row.key(false)?;
                    let mut spec = Export::new(name, entry, group);
                    spec.span = Some(at.span);
                    exports.push(Pending {
                        spec,
                        entry: entry_at,
                        profile: None,
                        options: Vec::new(),
                    });
                }
                _ => return Err(spelling(t, format!("unknown PM declaration {field}"))),
            }
        } else {
            if *indentation.get_or_insert(pad) != pad {
                return Err(bad(t, "inconsistent PM indentation"));
            }
            if !options.insert(field) && (field != "map" || block != "export") {
                return Err(bad(t, format!("duplicate {field}")));
            }
            match block {
                "entry" => {
                    row.expect("=")?;
                    let v = row.current();
                    if field.contains('-')
                        || (!matches!(v.tag, Tag::Number | Tag::String)
                            && !matches!(v.text, "true" | "false"))
                    {
                        return Err(bad(v, "expected a PF input and scalar literal"));
                    }
                    row.index += 1;
                    doc.entries
                        .last_mut()
                        .unwrap()
                        .inputs
                        .insert(field.into(), v.text.into());
                }
                "typst" => {
                    let layout = doc.layouts.last_mut().unwrap();
                    match field {
                        "inputs" => layout.inputs = row.list()?,
                        "fonts" => layout.fonts = row.list()?,
                        _ => return Err(spelling(t, format!("unknown Typst field {field}"))),
                    }
                }
                "export" => row.option(exports.last_mut().unwrap(), t)?,
                _ => return Err(bad(t, "unexpected indentation")),
            }
        }
        if row.index != row.tokens.len() {
            return Err(bad(row.current(), "unexpected token at end of PM line"));
        }
    }
    if entries.is_empty() {
        return Err(bad(*eof, "Printarium.pm requires at least one entry"));
    }
    for export in exports {
        doc.exports.push(export.finish(&entries, &doc.profiles)?);
    }
    Ok(doc)
}
