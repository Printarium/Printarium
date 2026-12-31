use super::{
    calls, features, fixes, format, imports, marks, outline, paths, printing, rename, semantic,
    send,
};
use crate::diagnostic::{self, Position};
use crate::{ast::Span, check, loader};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;
use url::Url;

pub(super) fn file(uri: &str) -> Option<PathBuf> {
    let url = Url::parse(uri).ok()?;
    if url.scheme() != "file"
        || url.host().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    url.to_file_path().ok()
}

fn position(p: Position) -> Value {
    json!({"line":p.line.saturating_sub(1),"character":p.utf16})
}

pub(super) fn range(source: &str, span: Span) -> Value {
    json!({
        "start":position(diagnostic::position(source,span.start)),
        "end":position(diagnostic::position(source,span.end))
    })
}

// The compiler stores original byte spans. The editor counts UTF-16 code units
// within the line, excluding the byte-order mark and the line terminator.
pub(super) fn byte(source: &str, p: &Value) -> Option<usize> {
    let line = usize::try_from(p["line"].as_u64()?).ok()?;
    let col = usize::try_from(p["character"].as_u64()?).ok()?;
    let text = source.strip_prefix('\u{feff}').unwrap_or(source);
    let start = if line == 0 {
        0
    } else {
        text.match_indices('\n').nth(line - 1)?.0 + 1
    };
    let row = text[start..].split('\n').next()?.trim_end_matches('\r');
    let offset = source.len() - text.len() + start;
    let mut units = 0;
    for (i, ch) in row.char_indices() {
        if units == col {
            return Some(offset + i);
        }
        units += ch.len_utf16();
        if units > col {
            return None;
        }
    }
    Some(offset + row.len())
}

fn changes(source: &str, edits: &Value) -> Option<String> {
    let mut text = source.to_owned();
    for edit in edits.as_array()? {
        let new = edit["text"].as_str()?;
        if let Some(range) = edit.get("range") {
            let start = byte(&text, &range["start"])?;
            let end = byte(&text, &range["end"])?;
            if start > end {
                return None;
            }
            text.replace_range(start..end, new);
        } else {
            text = new.to_owned();
        }
    }
    Some(text)
}

struct Document {
    uri: String,
    version: i64,
}

#[derive(Default)]
pub(super) struct Workspace {
    hierarchical: bool,
    pub(super) markdown: bool,
    pub(super) snippets: bool,
    pub(super) roots: Vec<PathBuf>,
    open: BTreeMap<PathBuf, Document>,
    pub(super) buffers: HashMap<PathBuf, String>,
    published: BTreeMap<String, Value>,
}

impl Workspace {
    pub(super) fn new(params: &Value) -> Self {
        let mut roots = Vec::new();
        if let Some(folders) = params["workspaceFolders"].as_array() {
            roots.extend(folders.iter().filter_map(|f| file(f["uri"].as_str()?)));
        }
        if roots.is_empty() {
            roots.extend(params["rootUri"].as_str().and_then(file));
        }
        Self {
            hierarchical: params
                .pointer(
                    "/capabilities/textDocument/documentSymbol/hierarchicalDocumentSymbolSupport",
                )
                .and_then(Value::as_bool)
                .unwrap_or(false),
            markdown: params
                .pointer("/capabilities/textDocument/hover/contentFormat")
                .and_then(Value::as_array)
                .is_some_and(|formats| formats.iter().any(|f| f == "markdown")),
            snippets: params
                .pointer("/capabilities/textDocument/completion/completionItem/snippetSupport")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            roots,
            ..Self::default()
        }
    }

    pub(super) fn open_uri(&self, path: &Path) -> Option<&str> {
        self.open.get(path).map(|doc| doc.uri.as_str())
    }

    pub(super) fn sources(&self, root: &Path) -> Option<BTreeMap<PathBuf, String>> {
        loader::editor_sources(root, &self.buffers)
    }

    pub(super) fn root<'a>(&'a self, path: &'a Path) -> Option<&'a Path> {
        self.roots
            .iter()
            .filter(|r| path.starts_with(r))
            .max_by_key(|r| r.components().count())
            .map(PathBuf::as_path)
            .or_else(|| path.parent())
    }

    pub(super) fn uri(&self, root: &Path, logical: &Path) -> Option<String> {
        // The loader normalizes only paths below the root to NFC. Return the
        // editor's exact URI, even if that spelling has never existed on disk.
        let mut matches = self.open.iter().filter_map(|(path, doc)| {
            let relative = path.strip_prefix(root).ok()?.to_str()?;
            let normalized = relative.nfc().collect::<String>();
            (Path::new(&normalized) == logical).then_some(doc)
        });
        if let Some(doc) = matches.next() {
            return matches.next().is_none().then(|| doc.uri.clone());
        }
        // Preserve the client's root spelling, including symlinks and drive letters.
        let disk = loader::resolve_path(root, logical).ok()?;
        let relative = disk.strip_prefix(root.canonicalize().ok()?).ok()?;
        Some(Url::from_file_path(root.join(relative)).ok()?.into())
    }

    pub(super) fn update(&mut self, method: &str, params: &Value) -> Option<()> {
        if method == "workspace/didChangeWatchedFiles" {
            return Some(());
        }
        let doc = &params["textDocument"];
        let uri = doc["uri"].as_str()?;
        let path = file(uri)?;
        match method {
            "textDocument/didOpen" => {
                let version = doc["version"].as_i64()?;
                let text = doc["text"].as_str()?;
                self.buffers.insert(path.clone(), text.into());
                self.open.insert(
                    path,
                    Document {
                        uri: uri.into(),
                        version,
                    },
                );
            }
            "textDocument/didChange" => {
                let doc_version = doc["version"].as_i64()?;
                let open = self.open.get_mut(&path)?;
                if doc_version <= open.version {
                    return None;
                }
                let text = self.buffers.get_mut(&path)?;
                *text = changes(text, &params["contentChanges"])?;
                open.version = doc_version;
            }
            "textDocument/didClose" => {
                self.open.remove(&path)?;
                self.buffers.remove(&path);
            }
            "textDocument/didSave" => (),
            _ => return None,
        }
        Some(())
    }

    // A changed module can invalidate callers even when their text is unchanged.
    // Check the reachable graph of each open document, never the workspace tree.
    pub(super) fn publish(&mut self, out: &mut impl Write) -> io::Result<()> {
        let mut diagnostics: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for (path, doc) in &self.open {
            diagnostics.entry(doc.uri.clone()).or_default();
            let root = self.root(path);
            let (errors, recover) = if path.extension().is_some_and(|e| e == "pm") {
                (
                    marks::validate(path, &self.buffers[path], &self.buffers)
                        .err()
                        .into_iter()
                        .collect(),
                    true,
                )
            } else {
                match loader::load_document(path, root, &self.buffers) {
                    Ok(program) => {
                        let errors = check::editor_diagnostics(&program);
                        if errors.is_empty() {
                            diagnostics
                                .entry(doc.uri.clone())
                                .or_default()
                                .extend(imports::hints(&program.modules[0]));
                        }
                        (errors, false)
                    }
                    Err(err) => (vec![err], true),
                }
            };
            for err in errors {
                let uri = root
                    .filter(|_| !err.path.as_os_str().is_empty())
                    .and_then(|r| self.uri(r, &err.path))
                    .unwrap_or_else(|| doc.uri.clone());
                let item = json!({
                    "range":{"start":position(err.start),"end":position(err.end)},
                    "severity":1,"source":"prtm","message":err.message,"data":err.kind
                });
                let local = uri == doc.uri;
                let items = diagnostics.entry(uri).or_default();
                if !items.contains(&item) {
                    items.push(item.clone());
                    if recover && local {
                        for extra in fixes::additional(path, &self.buffers[path], &item) {
                            if !items.contains(&extra) {
                                items.push(extra);
                            }
                        }
                    }
                }
            }
        }

        let mut next = BTreeMap::new();
        for (uri, items) in diagnostics {
            let mut report = json!({"uri":uri,"diagnostics":items});
            if let Some(open) = file(&uri).and_then(|p| self.open.get(&p)) {
                report["version"] = open.version.into();
            }
            let old = self.published.remove(&uri);
            if old.as_ref() != Some(&report) {
                publish(out, &report)?;
            }
            next.insert(uri, report);
        }
        for uri in self.published.keys() {
            publish(out, &json!({"uri":uri,"diagnostics":[]}))?;
        }
        self.published = next;
        Ok(())
    }

    pub(super) fn query(&self, method: &str, params: &Value) -> Option<Value> {
        let mut result = self.answer(method, params)?;
        if method == "textDocument/references"
            && params["context"]["includeDeclaration"] == false
            && let Some(items) = result.as_array_mut()
            && let Some(target) = self.answer("textDocument/definition", params)
        {
            items.retain(|item| *item != target);
        }
        Some(result)
    }

    fn answer(&self, method: &str, params: &Value) -> Option<Value> {
        if method == "workspace/symbol" {
            return Some(outline::search(self, params["query"].as_str()?));
        }
        let path = file(params["textDocument"]["uri"].as_str()?)?;
        let source = self.buffers.get(&path)?;
        let root = self.root(&path);
        let pm = path.extension().is_some_and(|e| e == "pm");
        match method {
            "textDocument/documentColor" | "textDocument/colorPresentation" => {
                return Some(if pm {
                    json!([])
                } else {
                    printing::colors(source, params, method == "textDocument/colorPresentation")
                });
            }
            "textDocument/inlayHint" if pm => return Some(json!([])),
            "textDocument/documentSymbol" => {
                return Some(outline::document(
                    &path,
                    source,
                    self.open_uri(&path)?,
                    self.hierarchical,
                ));
            }
            "textDocument/formatting" | "textDocument/rangeFormatting" => {
                return Some(format::edits(source, pm, params));
            }
            "textDocument/codeAction" => {
                let published = self
                    .published
                    .get(params["textDocument"]["uri"].as_str()?)
                    .and_then(|p| p["diagnostics"].as_array())
                    .map_or(&[][..], Vec::as_slice);
                return Some(fixes::actions(
                    &path,
                    root,
                    &self.buffers,
                    source,
                    params,
                    published,
                ));
            }
            _ => {}
        }
        let tokens = method == "textDocument/semanticTokens/full";
        let offset = if tokens || method == "textDocument/inlayHint" {
            source.len()
        } else {
            byte(source, &params["position"])?
        };
        if method == "textDocument/hover"
            && let Some(quantity) = printing::quantity(source, offset, pm)
        {
            return Some(quantity);
        }
        if matches!(
            method,
            "textDocument/rename"
                | "textDocument/prepareRename"
                | "textDocument/definition"
                | "textDocument/references"
        ) {
            if let Some(answer) = rename::query(self, method, params, &path, source, offset) {
                return Some(answer);
            }
            if matches!(method, "textDocument/rename" | "textDocument/prepareRename") {
                return Some(Value::Null);
            }
        }
        if method == "textDocument/completion" {
            if let Some(items) = paths::complete(
                &path,
                if pm { path.parent() } else { root },
                &self.buffers,
                source,
                offset,
                pm,
            ) {
                return Some(items);
            }
            if matches!(
                params["context"]["triggerCharacter"].as_str(),
                Some("\"" | "/" | " " | ",")
            ) && !(pm && params["context"]["triggerCharacter"] == "\"")
            {
                return Some(Value::Null);
            }
            if let Some(items) = features::units(source, offset, pm) {
                return Some(items);
            }
        }
        if pm {
            if tokens {
                return Some(semantic::tokens(source, None, true));
            }
            if method == "textDocument/signatureHelp" {
                return Some(Value::Null);
            }
            return Some(marks::answer(
                self,
                &path,
                source,
                offset,
                method,
                &self.buffers,
            ));
        }
        let program = loader::load_document(&path, root, &self.buffers)
            .ok()
            .or_else(|| features::partial(&path, root, &self.buffers, source, offset));
        if tokens {
            return Some(semantic::tokens(source, program.as_ref(), false));
        }
        if method == "textDocument/inlayHint" {
            return Some(printing::inlay(source, program.as_ref(), params));
        }
        if method == "textDocument/signatureHelp" {
            return Some(calls::signature_help(source, offset, program.as_ref()));
        }
        Some(features::answer(
            self,
            method,
            source,
            offset,
            program.as_ref(),
        ))
    }
}

fn publish(out: &mut impl Write, report: &Value) -> io::Result<()> {
    send(
        out,
        &json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":report}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_are_sequential_and_never_split_a_scalar() {
        let source = "\u{feff}A\r\n🧪x";
        let at = |column| json!({"line":1,"character":column});
        assert_eq!(byte(source, &at(1)), None);
        let edits = json!([
          {"range":{"start":at(0),"end":at(2)},"text":"◆"},
          {"range":{"start":at(1),"end":at(2)},"text":"●"}
        ]);
        assert_eq!(changes(source, &edits).unwrap(), "\u{feff}A\r\n◆●");
    }
}
