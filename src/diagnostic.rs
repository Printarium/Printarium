use crate::ast::Span;
use std::{fmt, path::Path};

/// Native messages follow the OS locale. Keep the error kind and numeric code
/// for those errors, and preserve the compiler's own detailed diagnostics.
pub(crate) fn io_message(error: std::io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => format!("{} (os error {code})", error.kind()),
        None => error.to_string(),
    }
}

/// One-based Unicode scalar coordinates for humans and zero-based UTF-16 offset for editors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
    pub utf16: usize,
}

pub fn position(source: &str, byte: usize) -> Position {
    let start = &source[..source.floor_char_boundary(byte.min(source.len()))];
    let line = 1 + start.bytes().filter(|c| *c == b'\n').count();
    let content = start
        .strip_prefix('\u{feff}')
        .unwrap_or(start)
        .rsplit('\n')
        .next()
        .unwrap()
        .trim_end_matches('\r');
    Position {
        line,
        column: 1 + content.chars().count(),
        utf16: content.encode_utf16().count(),
    }
}

/// Semantic details used by recovery and code actions. Wording is for readers.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum DiagnosticKind {
    Undefined(String),
    Function(String),
    Module(String),
    Type(String),
    Parameter,
    Field,
    ScalarInput,
    Length,
    Angle,
    Budget,
    Duplicate,
    PmName,
    UnclosedString,
    Delimiter,
}

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub(crate) kind: Option<Box<DiagnosticKind>>,
    pub path: Box<Path>,
    pub span: Span,
    pub start: Position,
    pub end: Position,
    pub message: String,
}
pub fn format(path: &Path, source: &str, span: Span, message: &str) -> Diagnostic {
    Diagnostic {
        kind: None,
        path: path.into(),
        span,
        start: position(source, span.start),
        end: position(source, span.end),
        message: message.into(),
    }
}

impl Diagnostic {
    pub(crate) fn with_kind(mut self, kind: DiagnosticKind) -> Self {
        self.kind = Some(Box::new(kind));
        self
    }
}

impl crate::ast::Error {
    pub(crate) fn with_kind(mut self, kind: DiagnosticKind) -> Self {
        self.kind = Some(Box::new(kind));
        self
    }

    pub(crate) fn locate(self, path: &Path, source: &str) -> Diagnostic {
        Diagnostic {
            kind: self.kind,
            ..format(path, source, self.span, &self.message)
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.path.as_os_str().is_empty() {
            write!(
                f,
                "{}:{}:{}: ",
                self.path.to_string_lossy().replace('\\', "/"),
                self.start.line,
                self.start.column
            )?;
        }
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for Diagnostic {}
impl From<String> for Diagnostic {
    fn from(message: String) -> Self {
        format(Path::new(""), "", Span { start: 0, end: 0 }, &message)
    }
}
impl From<&str> for Diagnostic {
    fn from(message: &str) -> Self {
        Self::from(message.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coordinates_preserve_utf8_and_separate_utf16() {
        let source = "\u{feff}◆🟦\r\n●▲";
        assert_eq!(
            position(source, 3),
            Position {
                line: 1,
                column: 1,
                utf16: 0
            }
        );
        assert_eq!(
            position(source, 10),
            Position {
                line: 1,
                column: 3,
                utf16: 3
            }
        );
        let span = Span { start: 15, end: 18 };
        let d = format(Path::new("sample.pf"), source, span, "invalid character");
        assert_eq!(d.to_string(), "sample.pf:2:2: invalid character");
        assert_eq!(d.end.utf16, 2);
        assert_eq!(&source[d.span.start..d.span.end], "▲");
    }
}
