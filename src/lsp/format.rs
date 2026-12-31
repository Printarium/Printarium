//! Whitespace-only formatting for PF designs and PM projects.
use super::workspace::{byte, range};
use crate::ast::Span;
use crate::syntax::lexer::{self, Tag, Token};
use crate::{pm, pm::MANIFEST, syntax};
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn edits(source: &str, pm: bool, params: &Value) -> Value {
    // The editor's first character is after the BOM. Don't put another BOM
    // in the replacement even when the first line has changed.
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let selected = match params.get("range") {
        Some(r) => {
            let (Some(start), Some(end)) = (byte(source, &r["start"]), byte(source, &r["end"]))
            else {
                return json!([]);
            };
            if start >= end {
                return json!([]);
            }
            Span { start, end }
        }
        None => Span {
            start: 0,
            end: source.len(),
        },
    };
    let scan = if pm { lexer::marks } else { lexer::layout };
    // Work on syntax only. A missing import or a type error needn't disable
    // formatting, and no resource or other document is opened here.
    if (pm && pm::parse(Path::new(MANIFEST), source).is_err())
        || (!pm && syntax::parse(source).is_err())
    {
        return json!([]);
    }
    let Ok(words) = scan(source) else {
        return json!([]);
    };
    let options = &params["options"];
    let width = options["tabSize"].as_u64().unwrap_or(2).clamp(1, 16) as usize;
    // PF suites require spaces even when the editor normally inserts tabs.
    let unit = if pm && options["insertSpaces"] == false {
        "\t".into()
    } else {
        " ".repeat(width)
    };
    let style = Style {
        pm,
        unit,
        trim: options["trimTrailingWhitespace"].as_bool().unwrap_or(true),
        selected,
    };
    let partial = params.get("range").is_some();
    // A selected subset of an indented block may need its original padding
    // to stay aligned with siblings outside the selection. Retry only spacing.
    for indent in [true, false] {
        let mut result = style.render(source, &words, indent);
        if !partial {
            finish(&mut result, options);
        }
        if result == source {
            break;
        }
        let signature = |w: &Token<'_>| (w.tag, w.span.start == w.span.end);
        // Include layout markers and implicit separators in the comparison.
        // PM also requires a common physical indentation for each block.
        if let Ok(after) = scan(&result)
            && words.len() == after.len()
            && words
                .iter()
                .zip(&after)
                .all(|(a, b)| a.text == b.text && signature(a) == signature(b))
            && (!pm || pm::parse(Path::new(MANIFEST), &result).is_ok())
        {
            return change(source, &result);
        }
        if !partial {
            break;
        }
    }
    json!([])
}

struct Style {
    pm: bool,
    unit: String,
    trim: bool,
    selected: Span,
}

impl Style {
    fn render(&self, source: &str, words: &[Token<'_>], indent: bool) -> String {
        let mut output = String::with_capacity(source.len());
        let mut copied = 0;
        // Only modify gaps fully contained in the selection. A delimiter in
        // a comment or quoted path can never enter this stream.
        let mut gap = |from: usize, to: usize, new: &str| {
            if from >= self.selected.start
                && from < self.selected.end
                && to <= self.selected.end
                && &source[from..to] != new
            {
                output.push_str(&source[copied..from]);
                output.push_str(new);
                copied = to;
            }
        };
        let mut cursor = words.iter().copied().peekable();
        let mut block = 0usize;
        let mut opens = Vec::new();
        let mut row = Vec::new();
        let mut start = 0;
        for physical in source.split_inclusive('\n') {
            let line = physical.trim_end_matches(['\r', '\n']);
            let end = start + line.len();
            row.clear();
            while let Some(&word) = cursor.peek().filter(|t| t.span.start < end) {
                cursor.next();
                match word.text {
                    "<indent>" => block += 1,
                    "<dedent>" => block -= 1,
                    _ if word.span.start != word.span.end => row.push(word),
                    _ => (),
                }
            }
            if let Some(first) = row.first() {
                // Several delimiters opened together, e.g. "[part(", occupy
                // one visual level. Closing lines align with their opener.
                let mut level = if self.pm {
                    usize::from(first.span.start > start)
                } else {
                    opens.last().map_or(block, |n| n + 1)
                };
                for (index, word) in row.iter().enumerate() {
                    match word.text {
                        ")" | "]" => {
                            let opening = opens.pop().unwrap_or(block);
                            if index == 0 {
                                level = opening;
                            }
                        }
                        "(" | "[" => opens.push(level),
                        _ => (),
                    }
                }
                if indent {
                    gap(start, first.span.start, &self.unit.repeat(level));
                }
                for i in 1..row.len() {
                    let space = if separate(&row, i, self.pm) { " " } else { "" };
                    gap(row[i - 1].span.end, row[i].span.start, space);
                }
                let tail = row.last().unwrap().span.end;
                // Add missing separation but respect aligned comment columns
                // such as the face labels in the carton examples.
                if source[tail..end].starts_with("//") {
                    gap(tail, tail, " ");
                }
            }
            // Preserve standalone comments, including the author's alignment.
            // A blank line is still a line even when its spaces are removed.
            if self.trim {
                let trimmed = start + line.trim_end_matches([' ', '\t']).len();
                if trimmed < end {
                    gap(trimmed, end, "");
                }
            }
            start += physical.len();
        }
        output.push_str(&source[copied..]);
        output
    }
}

fn separate(row: &[Token<'_>], i: usize, pm: bool) -> bool {
    let prev = row[i - 1];
    let current = row[i].text;
    // Keep the dots of a relative path tight, but never attach them to
    // either keyword in `from .. import marks` or `from .tools import (...)`.
    if !pm && (matches!(prev.text, "from" | "import") || current == "import") {
        return true;
    }
    if matches!(current, ")" | "]" | "," | ":" | "." | "..")
        || matches!(prev.text, "(" | "[" | "." | "..")
    {
        return false;
    }
    if !pm
        && matches!(current, "(" | "[")
        && (prev.tag == Tag::Name || matches!(prev.text, ")" | "]" | "fold"))
    {
        return false;
    }
    // A minus can begin a new (implicitly comma-separated) element. Only
    // preceding values on this same physical line make it a binary operator.
    if prev.text == "-" {
        return i >= 2
            && (row[i - 2].tag != Tag::Symbol
                || matches!(row[i - 2].text, ")" | "]" | "true" | "false"));
    }
    true
}

fn finish(result: &mut String, options: &Value) {
    if options["trimFinalNewlines"] == true {
        let content = result.trim_end_matches(['\n', '\r', ' ', '\t']).len();
        if let Some(n) = result[content..].find('\n') {
            result.truncate(content + n + 1);
        }
    }
    if options["insertFinalNewline"] == true && !result.is_empty() && !result.ends_with('\n') {
        let crlf = result
            .split_once('\n')
            .is_some_and(|(first, _)| first.ends_with('\r'));
        result.push_str(if crlf { "\r\n" } else { "\n" });
    }
}

// Keep both the unchanged prefix and suffix outside the editor replacement.
fn change(source: &str, after: &str) -> Value {
    let start = source
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let mut suffix = source[start..]
        .bytes()
        .rev()
        .zip(after[start..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    // When trimming blank lines in a mixed-EOL file only the LF may match.
    // LSP has no position between CR and LF, so include both in the edit.
    if suffix > 0
        && [source, after].iter().any(|text| {
            let (left, right) = text.split_at(text.len() - suffix);
            left.ends_with('\r') && right.starts_with('\n')
        })
    {
        suffix -= 1;
    }
    let span = Span {
        start,
        end: source.len() - suffix,
    };
    json!([{"range":range(source,span), "newText":&after[start..after.len()-suffix]}])
}
