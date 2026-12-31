//! Declaration lists stay available while the function under the cursor is
//! incomplete. A top-level declaration ends before the next top-level row.
use super::semantic;
use super::workspace::Workspace;
use crate::ast::Span;
use crate::syntax::lexer::{Tag, Token, decode};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;
use url::Url;

pub(super) struct Lines<'a> {
    source: &'a str,
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        let mut starts = vec![usize::from(source.starts_with('\u{feff}')) * 3];
        starts.extend(source.match_indices('\n').map(|(i, _)| i + 1));
        Self { source, starts }
    }

    pub(super) fn position(&self, at: usize) -> Value {
        let line = self.starts.partition_point(|&p| p <= at).saturating_sub(1);
        let row = &self.source[self.starts[line].min(at)..at];
        json!({"line":line, "character":row.trim_end_matches('\r').encode_utf16().count()})
    }

    pub(super) fn range(&self, span: Span) -> Value {
        json!({"start":self.position(span.start),"end":self.position(span.end)})
    }
}

fn declaration(row: &[Token<'_>], pm: bool) -> Option<(usize, u8, &'static str)> {
    let t = row.first()?;
    let next = row.get(1)?.text;
    let third = row.get(2).map(|t| t.text);
    Some(if pm {
        match t.text {
            "entry" => (1, 2, "PF entry"),
            "export" => (1, 24, "export"),
            "profile" => (1, 14, "ICC profile"),
            "typst" => (1, 1, "Typst layout"),
            _ => return None,
        }
    } else {
        match t.text {
            "input" => (1, 14, "input"),
            "type" if row.iter().any(|t| t.text == "=") => (1, 10, "choice"),
            "type" => (1, 23, "record"),
            "emit" if third == Some("=") => (1, 24, "output group"),
            "emit" => (0, 24, "output"),
            _ if next == "=" => (0, 13, "binding"),
            _ if t.tag == Tag::Name && matches!(next, "(" | "[") => (0, 12, "function"),
            _ => return None,
        }
    })
}

fn collect(path: &Path, source: &str, location: Option<(&str, &str)>, out: &mut Vec<Value>) {
    let pm = path.extension().is_some_and(|s| s == "pm");
    let tokens = semantic::scan(source, pm);
    let lines = Lines::new(source);
    let mut starts = vec![];
    let mut depth = 0usize;
    for (i, t) in tokens.iter().enumerate() {
        let start = t.span.start;
        if depth == 0 && (start == lines.starts[0] || source[..start].ends_with('\n')) {
            starts.push(i)
        }
        match t.text {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            _ => (),
        }
    }
    starts.push(tokens.len());
    for pair in starts.windows(2) {
        if out.len() >= 4096 {
            break;
        }
        let row = &tokens[pair[0]..pair[1]];
        let block = Span {
            start: row[0].span.start,
            end: row.last().unwrap().span.end,
        };
        let mut add = |token: &Token<'_>, kind: u8, detail: &str, block: Span| {
            if out.len() >= 4096 {
                return;
            }
            let name = match token.tag {
                Tag::Name => token.text.to_owned(),
                Tag::String => decode(token.text),
                Tag::Symbol if token.text == "emit" => path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("emit")
                    .to_owned(),
                _ => return,
            };
            let selection = lines.range(token.span);
            if let Some((uri, query)) = location {
                if !name.to_lowercase().contains(query) {
                    return;
                }
                out.push(
                    json!({"name":name,"kind":kind,"location":{"uri":uri,"range":selection},
                "containerName":path.file_name().and_then(|s|s.to_str())}),
                );
            } else {
                out.push(json!({"name":name,"kind":kind,"detail":detail,
                "range":lines.range(block),"selectionRange":selection}));
            }
        };
        if !pm && matches!(row[0].text, "import" | "from") {
            // Parse just this declaration so a later unfinished expression
            // never hides an otherwise complete, possibly multiline import.
            let Ok(bindings) = crate::syntax::imports(&source[block.start..block.end]) else {
                continue;
            };
            for binding in &bindings {
                let at = block.start + binding.alias_span.start;
                let index = row.partition_point(|w| w.span.start < at);
                let Some(token) = row.get(index) else {
                    continue;
                };
                let span = if bindings.len() == 1 {
                    block
                } else {
                    Span {
                        start: block.start + binding.name_span.start,
                        end: token.span.end,
                    }
                };
                let kind = if binding.member.is_some() { 13 } else { 2 };
                add(token, kind, "import", span);
            }
        } else if let Some((i, kind, detail)) = declaration(row, pm)
            && let Some(token) = row.get(i)
        {
            add(token, kind, detail, block);
        }
    }
}

pub(super) fn document(path: &Path, source: &str, uri: &str, hierarchical: bool) -> Value {
    let mut symbols = Vec::new();
    collect(
        path,
        source,
        (!hierarchical).then_some((uri, "")),
        &mut symbols,
    );
    Value::Array(symbols)
}

pub(super) fn search(ws: &Workspace, query: &str) -> Value {
    let query = query.to_lowercase();
    let mut symbols = Vec::new();
    let mut seen = BTreeSet::new();
    let mut add = |path: &Path, source: &str| {
        if symbols.len() >= 4096 || !seen.insert(path.to_owned()) {
            return;
        }
        if let Some(uri) = ws
            .open_uri(path)
            .map(str::to_owned)
            .or_else(|| Url::from_file_path(path).ok().map(String::from))
        {
            collect(path, source, Some((&uri, &query)), &mut symbols)
        }
    };
    for (p, s) in &ws.buffers {
        add(p, s)
    }
    for root in &ws.roots {
        if let Some(files) = ws.sources(root) {
            for (p, s) in files {
                add(&p, &s)
            }
        }
    }
    Value::Array(symbols)
}
