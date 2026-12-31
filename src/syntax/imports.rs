use super::{Error, Import, Parser, Result, Span, Tag, lexer};

pub(crate) fn identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !lexer::KEYWORDS.contains(&name)
}

/// Translate a dotted name to a path relative to its declaring module.
/// Only the first, non-relative "std" component names the bundled library.
pub(crate) fn module_path(dotted: &str) -> String {
    let rest = dotted.trim_start_matches('.');
    let (mut path, rest) = match dotted.len() - rest.len() {
        0 if rest == "std" => return "@".into(),
        0 => match rest.strip_prefix("std.") {
            Some(name) => ("@".to_owned(), name),
            None => (String::new(), rest),
        },
        1 => ("./".to_owned(), rest),
        n => ("../".repeat(n - 1), rest),
    };
    if !rest.is_empty() {
        path.push_str(&rest.replace('.', "/"));
        path.push_str(".pf");
    }
    path
}

/// Editors can inspect complete imports above an incomplete function.
pub(crate) fn imports(source: &str) -> Result<Vec<Import>> {
    Parser {
        tokens: lexer::layout(source)?,
        cursor: 0,
    }
    .imports()
}

impl Parser<'_> {
    fn module(&mut self, relative: bool) -> Result<(String, Span, Span)> {
        let start = self.token().span.start;
        let mut dotted = String::new();
        if relative {
            while matches!(self.token().text, "." | "..") {
                dotted.push_str(self.token().text);
                self.cursor += 1;
            }
            if !dotted.is_empty() && self.token().text == "import" {
                let span = self.span_from(start);
                return Ok((module_path(&dotted), span, span));
            }
        }
        let mut leaf = self.token().span;
        if self.token().tag != Tag::Name {
            return self.fail("expected a dotted module name");
        }
        dotted.push_str(&self.name()?);
        while self.take(".") {
            leaf = self.token().span;
            dotted.push('.');
            dotted.push_str(&self.name()?);
        }
        Ok((module_path(&dotted), self.span_from(start), leaf))
    }

    pub(super) fn imports(&mut self) -> Result<Vec<Import>> {
        let mut result = Vec::new();
        let mut remaining = 16 * 1024 * 1024usize;
        while matches!(self.token().text, "import" | "from") {
            let start = self.token().span.start;
            let first = result.len();
            let source = self.take("from").then(|| self.module(true)).transpose()?;
            self.expect("import")?;
            let grouped = source.is_some() && self.take("(");
            loop {
                let (path, path_span, name_span, member) = if let Some((base, span, _)) = &source {
                    if self.token().text == "*" {
                        return self.fail("wildcard imports are not supported; name each import");
                    }
                    let name = self.token().span;
                    let item = self.name()?;
                    // Bound path expansion for a very long common prefix and a list of names.
                    remaining = remaining.checked_sub(base.len()).ok_or_else(|| Error {
                        kind: None,
                        span: name,
                        message: "import path size limit exceeded".into(),
                    })?;
                    if base.ends_with('/') || base == "@" {
                        (format!("{base}{item}.pf"), *span, name, None)
                    } else {
                        (base.clone(), *span, name, Some(item))
                    }
                } else {
                    let (path, span, name) = self.module(false)?;
                    (path, span, name, None)
                };
                let (alias, alias_span) = if self.take("as") {
                    let span = self.token().span;
                    (self.name()?, span)
                } else {
                    (self.tokens[self.cursor - 1].text.to_owned(), name_span)
                };
                result.push(Import {
                    span: path_span,
                    path_span,
                    name_span,
                    alias_span,
                    alias,
                    member,
                    path,
                });
                if !self.take(",") || grouped && self.token().text == ")" {
                    break;
                }
            }
            if grouped {
                self.expect(")")?;
            }
            let span = self.span_from(start);
            self.expect("<nl>")?;
            for binding in &mut result[first..] {
                binding.span = span;
            }
        }
        if self.token().text == "use" && self.tokens[self.cursor + 1].tag == Tag::String {
            return self.fail("expected 'import module' or 'from module import name'");
        }
        Ok(result)
    }
}
