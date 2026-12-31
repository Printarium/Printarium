use crate::ast::{Error, Span};

pub(crate) const TOKEN_LIMIT: usize = 250_000;
pub(crate) const UNITS: &[&str] = &["mm", "pt", "deg"];

pub(crate) const KEYWORDS: &[&str] = &[
    "import", "from", "as", "input", "type", "match", "fold", "for", "in", "emit", "require", "if",
    "else", "true", "false", "not", "and", "or",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tag {
    Name,
    Number,
    String,
    Symbol,
    Eof,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Token<'a> {
    pub text: &'a str,
    pub tag: Tag,
    pub span: Span,
}

fn error(src: &str, at: usize, message: &str) -> Error {
    let end = at + src[at..].chars().next().map_or(0, char::len_utf8);
    Error {
        kind: None,
        span: Span { start: at, end },
        message: message.into(),
    }
}

fn word(c: &u8) -> bool {
    c.is_ascii_alphanumeric() || *c == b'_'
}

// Leave unit conversion to the evaluator, including decimal exponents.
fn number(src: &str, start: usize) -> Result<usize, Error> {
    let bytes = src.as_bytes();
    let mut at = start;
    let digit = |i| bytes.get(i).is_some_and(u8::is_ascii_digit);
    if bytes[at] == b'0' && digit(at + 1) {
        return Err(error(src, at + 1, "unexpected leading zero"));
    }
    while digit(at) {
        at += 1;
    }
    if bytes.get(at) == Some(&b'.') && digit(at + 1) {
        at += 1;
        while digit(at) {
            at += 1;
        }
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        at += 1;
        if matches!(bytes.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        if !digit(at) {
            return Err(error(src, at, "expected digits in the exponent"));
        }
        while digit(at) {
            at += 1;
        }
    }
    for &suffix in UNITS {
        if src[at..].starts_with(suffix) {
            at += suffix.len();
            break;
        }
    }
    if bytes.get(at).is_some_and(word) {
        return Err(error(
            src,
            at,
            "invalid numeric suffix: expected mm, pt or deg",
        ));
    }
    Ok(at)
}

fn quoted(src: &str, start: usize) -> Result<usize, Error> {
    let mut escape = false;
    for (offset, ch) in src[start + 1..].char_indices() {
        let at = start + 1 + offset;
        if escape {
            if !matches!(ch, '"' | '\\' | 'n' | 'r' | 't') {
                return Err(error(src, at, "invalid string escape"));
            }
            escape = false;
        } else {
            match ch {
                '"' => return Ok(at + 1),
                '\\' => escape = true,
                '\0'..='\u{1f}' => {
                    return Err(
                        error(src, at, "control characters in strings must be escaped")
                            .with_kind(crate::diagnostic::DiagnosticKind::UnclosedString),
                    );
                }
                _ => (),
            }
        }
    }
    Err(error(src, start, "unterminated string")
        .with_kind(crate::diagnostic::DiagnosticKind::UnclosedString))
}

pub(crate) fn decode(text: &str) -> String {
    let mut chars = text[1..text.len() - 1].chars();
    let mut value = String::new();
    while let Some(ch) = chars.next() {
        value.push(if ch == '\\' {
            match chars.next().expect("escape checked by quoted") {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                literal => literal,
            }
        } else {
            ch
        });
    }
    value
}

pub(crate) fn lex(src: &str) -> Result<Vec<Token<'_>>, Error> {
    tokenize(src, false)
}

/// PM has no reserved words. A hyphen belongs to a word or a signed number.
pub(crate) fn marks(src: &str) -> Result<Vec<Token<'_>>, Error> {
    tokenize(src, true)
}

fn tokenize(src: &str, marks: bool) -> Result<Vec<Token<'_>>, Error> {
    let mut tokens = Vec::new();
    let bytes = src.as_bytes();
    let mut at = if src.starts_with('\u{feff}') { 3 } else { 0 };
    while at < src.len() {
        let start = at;
        let rest = &src[at..];
        let tag = match bytes[at] {
            b' ' | b'\t' | b'\n' => {
                at += 1;
                continue;
            }
            b'\r' if rest.starts_with("\r\n") => {
                at += 2;
                continue;
            }
            b'/' if rest.starts_with("//") => {
                at += rest.find(['\r', '\n']).unwrap_or(rest.len());
                continue;
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                while bytes
                    .get(at)
                    .is_some_and(|b| word(b) || marks && *b == b'-')
                {
                    at += 1;
                }
                let text = &src[start..at];
                if !marks && KEYWORDS.contains(&text) {
                    Tag::Symbol
                } else {
                    Tag::Name
                }
            }
            b if b.is_ascii_digit()
                || marks && b == b'-' && bytes.get(start + 1).is_some_and(u8::is_ascii_digit) =>
            {
                at = number(src, start + usize::from(b == b'-'))?;
                if marks && matches!(bytes.get(at), Some(b'.' | b'-')) {
                    return Err(error(src, at, "invalid number suffix"));
                }
                Tag::Number
            }
            b'"' => {
                at = quoted(src, start)?;
                Tag::String
            }
            _ => {
                if matches!(rest.get(..2), Some(".." | "=>" | "==" | "!=" | "<=" | ">=")) {
                    at += 2;
                } else if b";.,:(){}[]!=<>+-*/%|".contains(&bytes[at]) {
                    at += 1;
                } else {
                    return Err(error(src, at, "invalid character"));
                }
                Tag::Symbol
            }
        };
        if tokens.len() >= TOKEN_LIMIT {
            return Err(error(src, start, "too many tokens in one file"));
        }
        tokens.push(Token {
            tag,
            text: &src[start..at],
            span: Span { start, end: at },
        });
    }
    tokens.push(Token {
        tag: Tag::Eof,
        text: "",
        span: Span { start: at, end: at },
    });
    Ok(tokens)
}

/// Layout markers have zero width. Raw tokens remain available for editors and PM.
/// Outside brackets a logical newline ends a declaration. Inside brackets only a
/// completed element followed by another element implies a comma.
pub(crate) fn layout(src: &str) -> Result<Vec<Token<'_>>, Error> {
    let tokens = lex(src)?;
    let mut out = Vec::with_capacity(tokens.len());
    let mut indents = vec![0];
    let mut depth = 0usize;
    let mut prev: Option<Token<'_>> = None;
    let mut end = usize::from(src.starts_with('\u{feff}')) * 3;
    for token in tokens {
        let start = token.span.start;
        let gap = &src[end..start];
        let eof = token.tag == Tag::Eof;
        let marker = |text, at| Token {
            text,
            tag: Tag::Symbol,
            span: Span { start: at, end: at },
        };
        if prev.is_none() || gap.contains('\n') || eof {
            if depth == 0 {
                if prev.is_some() {
                    out.push(marker("<nl>", end));
                }
                let width = if eof {
                    0
                } else {
                    let pad = gap.rsplit('\n').next().unwrap();
                    if pad.contains('\t') {
                        return Err(error(src, start - pad.len(), "use spaces for indentation"));
                    }
                    pad.len()
                };
                if width > *indents.last().unwrap() {
                    indents.push(width);
                    out.push(marker("<indent>", start));
                } else {
                    while width < *indents.last().unwrap() {
                        indents.pop();
                        out.push(marker("<dedent>", start));
                    }
                    if width != *indents.last().unwrap() {
                        return Err(error(src, start, "inconsistent indentation"));
                    }
                }
            } else if !eof
                && let Some(p) = prev
                && (p.tag != Tag::Symbol || matches!(p.text, ")" | "]" | "true" | "false"))
                && !matches!(token.text, "," | ")" | "]" | ".")
            {
                out.push(marker(",", end));
            }
        }
        match token.text {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            _ => (),
        }
        end = token.span.end;
        prev = Some(token);
        out.push(token);
    }
    Ok(out)
}
