//! PF syntax, as specified in docs/pf/grammar.lark. Semantic restrictions are
//! checked once all modules have been loaded.

mod imports;
pub(crate) mod lexer;
pub(crate) use imports::{identifier, imports, module_path};

#[cfg(test)]
mod tests;

use crate::ast::{
    Argument, Arm, Block, Data, Declaration, Emit, Entry, Error, Expr, File, Function, Identifier,
    Import, Input, Kind, Parameter, Producer, Span, Stmt, Type,
};
use lexer::{Tag, Token};

type Result<T> = std::result::Result<T, Error>;
pub(crate) const NESTING_LIMIT: u8 = 48;

pub fn parse(source: &str) -> Result<File> {
    let mut parser = Parser {
        tokens: lexer::layout(source)?,
        cursor: 0,
    };
    parser.file()
}

/// A PM binding uses exactly the literal grammar of a PF input.
pub(crate) fn literal(source: &str) -> Result<Kind> {
    let mut parser = Parser {
        tokens: lexer::lex(source)?,
        cursor: 0,
    };
    let value = parser.literal()?;
    if parser.token().tag != Tag::Eof {
        return parser.fail("expected a single input literal");
    }
    Ok(value.kind)
}

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    cursor: usize,
}

impl<'a> Parser<'a> {
    fn token(&self) -> Token<'a> {
        self.tokens[self.cursor]
    }

    fn fail<T>(&self, message: impl Into<String>) -> Result<T> {
        Err(Error {
            kind: None,
            span: self.token().span,
            message: message.into(),
        })
    }

    fn span_from(&self, start: usize) -> Span {
        Span {
            start,
            end: self.tokens[..self.cursor]
                .iter()
                .rev()
                .find(|t| t.span.start != t.span.end)
                .map_or(start, |t| t.span.end),
        }
    }

    fn take(&mut self, text: &str) -> bool {
        if self.token().text != text {
            return false;
        }
        self.cursor += 1;
        true
    }

    fn expect(&mut self, text: &str) -> Result<()> {
        if self.take(text) {
            Ok(())
        } else {
            if matches!(text, ")" | "]") {
                return self
                    .fail(format!("expected `{text}`"))
                    .map_err(|e| e.with_kind(crate::diagnostic::DiagnosticKind::Delimiter));
            }
            self.fail(match text {
                "<nl>" => "expected a newline".to_owned(),
                "<indent>" => "expected an indented block".to_owned(),
                "<dedent>" => "expected the end of the block".to_owned(),
                _ => format!("expected `{text}`"),
            })
        }
    }

    fn identifier(&mut self) -> Result<Identifier> {
        Ok(Identifier {
            span: self.token().span,
            text: self.name()?,
        })
    }
    fn name(&mut self) -> Result<String> {
        let t = self.token();
        if t.tag != Tag::Name {
            return self.fail("expected an identifier");
        }
        self.cursor += 1;
        Ok(t.text.to_owned())
    }

    fn string(&mut self) -> Result<String> {
        let t = self.token();
        if t.tag != Tag::String {
            return self.fail("expected a string literal");
        }
        self.cursor += 1;
        Ok(lexer::decode(t.text))
    }

    fn list<T>(
        &mut self,
        end: &str,
        mut item: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let mut items = Vec::new();
        while !self.take(end) {
            items.push(item(self)?);
            if !self.take(",") {
                self.expect(end)?;
                break;
            }
        }
        Ok(items)
    }

    fn file(&mut self) -> Result<File> {
        let imports = self.imports()?;
        let mut inputs = Vec::new();
        while self.token().text == "input" {
            let start = self.token().span.start;
            self.cursor += 1;
            let name = self.name()?;
            self.expect(":")?;
            let ty = self.identifier()?;
            self.expect("=")?;
            let default = self.literal()?;
            self.expect("<nl>")?;
            inputs.push(Input {
                span: self.span_from(start),
                name,
                ty,
                default,
            });
        }
        let mut functions = Vec::new();
        let mut types = Vec::new();
        while self.token().text == "type"
            || self.token().tag == Tag::Name
                && matches!(self.tokens[self.cursor + 1].text, "(" | "[")
        {
            if self.token().text == "type" {
                types.push(self.declaration()?);
            } else {
                functions.push(self.function()?);
            }
        }
        let entry = if self.token().tag == Tag::Eof {
            None
        } else {
            Some(self.entry()?)
        };
        if self.token().tag != Tag::Eof {
            return self.fail("emit must be the last statement in the entry file");
        }
        if !inputs.is_empty() && entry.is_none() {
            return self.fail("input declarations require an entry with emit");
        }
        Ok(File {
            imports,
            inputs,
            types,
            functions,
            entry,
        })
    }
    fn literal(&mut self) -> Result<Expr> {
        let start = self.token().span.start;
        let minus = self.take("-");
        let token = self.token();
        let kind = if token.tag == Tag::Number {
            self.cursor += 1;
            Kind::Number(if minus {
                format!("-{}", token.text)
            } else {
                token.text.into()
            })
        } else if !minus && (token.tag == Tag::String || matches!(token.text, "true" | "false")) {
            self.atom(0, &mut 0)?
        } else {
            return self.fail("expected a number, string or boolean literal");
        };
        Ok(Expr {
            span: self.span_from(start),
            kind,
        })
    }

    fn generics(&mut self) -> Result<Vec<String>> {
        if self.take("[") {
            let names = self.list("]", Self::name)?;
            if names.is_empty() {
                return self.fail("expected a type parameter");
            }
            Ok(names)
        } else {
            Ok(vec![])
        }
    }

    fn declaration(&mut self) -> Result<Declaration> {
        let start = self.token().span.start;
        self.expect("type")?;
        let name = self.name()?;
        let generics = self.generics()?;
        let data = if self.take("(") {
            Data::Record(self.list(")", |p| {
                let name = p.name()?;
                p.expect(":")?;
                Ok((name, p.ty(0)?))
            })?)
        } else {
            self.expect("=")?;
            let mut variants = vec![];
            loop {
                let name = self.name()?;
                let payload = if self.take("(") {
                    self.list(")", |p| p.ty(0))?
                } else {
                    vec![]
                };
                variants.push((name, payload));
                if !self.take("|") {
                    break;
                }
            }
            Data::Choice(variants)
        };
        self.expect("<nl>")?;
        Ok(Declaration {
            span: self.span_from(start),
            name,
            generics,
            data,
        })
    }

    fn function(&mut self) -> Result<Function> {
        let start = self.token().span.start;
        let name = self.name()?;
        let generics = self.generics()?;
        self.expect("(")?;
        let mut optional = false;
        let params = self.list(")", |p| {
            let name_span = p.token().span;
            let name = p.name()?;
            p.expect(":")?;
            let ty = p.ty(0)?;
            let default = p.take("=").then(|| p.expr(1, 0, &mut 0)).transpose()?;
            if default.is_none() && optional {
                return p.fail("required parameters must precede optional parameters");
            }
            optional = default.is_some();
            Ok(Parameter {
                name,
                name_span,
                ty,
                default,
            })
        })?;
        self.expect(":")?;
        let result = self.ty(0)?;
        self.expect("=")?;
        let body = self.value(0)?;
        Ok(Function {
            span: self.span_from(start),
            public: !name.starts_with('_'),
            name,
            generics,
            params,
            result,
            body,
        })
    }
    fn limit(&self, depth: u8) -> Result<()> {
        if depth >= NESTING_LIMIT {
            self.fail("syntax nesting limit exceeded")
        } else {
            Ok(())
        }
    }

    fn ty(&mut self, depth: u8) -> Result<Type> {
        self.limit(depth)?;
        if self.take("[") {
            let inner = self.ty(depth + 1)?;
            self.expect("]")?;
            Ok(Type::Array(Box::new(inner)))
        } else if self.take("(") {
            let items = self.list(")", |p| p.ty(depth + 1))?;
            if items.len() < 2 {
                return self.fail("tuple types require at least two elements");
            }
            Ok(Type::Tuple(items))
        } else {
            let start = self.token().span.start;
            let text = self.qualified()?;
            let name = Identifier {
                text,
                span: self.span_from(start),
            };
            let args = if self.take("[") {
                self.list("]", |p| p.ty(depth + 1))?
            } else {
                vec![]
            };
            Ok(Type::Named(name, args))
        }
    }

    fn qualified(&mut self) -> Result<String> {
        let mut name = self.name()?;
        if self.take(".") {
            name.push('.');
            name.push_str(&self.name()?);
        }
        Ok(name)
    }

    fn statements(&mut self, depth: u8) -> Result<Vec<Stmt>> {
        let mut stmts = vec![];
        loop {
            if self.take("require") {
                let test = self.expr(1, depth, &mut 0)?;
                self.expect(",")?;
                let message = self.string()?;
                self.expect("<nl>")?;
                stmts.push(Stmt::Require(test, message));
            } else if self.token().tag == Tag::Name && self.tokens[self.cursor + 1].text == "=" {
                let name = self.name()?;
                self.expect("=")?;
                let value = self.value(depth)?;
                stmts.push(Stmt::Let(name, value));
            } else {
                break;
            }
        }
        Ok(stmts)
    }

    fn entry(&mut self) -> Result<Entry> {
        let bindings = self.statements(0)?;
        let mut emits = Vec::new();
        loop {
            self.expect("emit")?;
            let span = self.token().span;
            let name = if self.token().tag == Tag::Name && self.tokens[self.cursor + 1].text == "="
            {
                let name = self.name()?;
                self.expect("=")?;
                Some(name)
            } else {
                None
            };
            if name.is_none() && !emits.is_empty() {
                return self.fail("name each output group when using multiple emit statements");
            }
            let expr = self.value(0)?;
            emits.push(Emit { name, span, expr });
            if self.token().text != "emit" {
                break;
            }
            if emits[0].name.is_none() {
                return self.fail("name each output group when using multiple emit statements");
            }
        }
        Ok(Entry { bindings, emits })
    }

    fn suite(&mut self, depth: u8) -> Result<Expr> {
        self.limit(depth)?;
        self.expect("<nl>")?;
        self.expect("<indent>")?;
        let start = self.token().span.start;
        let statements = self.statements(depth)?;
        let result = self.value(depth)?;
        self.expect("<dedent>")?;
        Ok(Expr {
            span: Span {
                start,
                end: result.span.end,
            },
            kind: Kind::Block(Box::new(Block { statements, result })),
        })
    }

    // A value consumes a complete logical line, including any indented suites.
    fn value(&mut self, depth: u8) -> Result<Expr> {
        self.limit(depth)?;
        let start = self.token().span.start;
        let kind = if self.token().text == "<nl>" {
            return self.suite(depth + 1);
        } else if self.take("if") {
            let test = self.expr(1, depth, &mut 0)?;
            let yes = self.suite(depth + 1)?;
            self.expect("else")?;
            let no = self.suite(depth + 1)?;
            Kind::If(Box::new(test), Box::new(yes), Box::new(no))
        } else if self.take("match") {
            let value = self.expr(1, depth, &mut 0)?;
            self.expect("<nl>")?;
            self.expect("<indent>")?;
            let mut arms = vec![];
            while !self.take("<dedent>") {
                let span = self.token().span;
                let name = self.qualified()?;
                let params = if self.take("(") {
                    self.list(")", Self::name)?
                } else {
                    vec![]
                };
                self.expect("=>")?;
                let body = self.value(depth + 1)?;
                arms.push(Arm {
                    span,
                    name,
                    params,
                    body,
                });
            }
            Kind::Match(Box::new(value), arms)
        } else if matches!(self.token().text, "fold" | "for") {
            let state = if self.take("fold") {
                let key = self.name()?;
                self.expect("=")?;
                Some((key, self.expr(1, depth, &mut 0)?))
            } else {
                None
            };
            self.expect("for")?;
            let name = self.name()?;
            self.expect("in")?;
            let source = self.expr(1, depth, &mut 0)?;
            let end = self
                .take("..")
                .then(|| self.expr(1, depth, &mut 0))
                .transpose()?;
            let body = self.suite(depth + 1)?;
            Kind::For(Box::new(Producer {
                state,
                name,
                source,
                end,
                body,
            }))
        } else {
            let expr = self.expr(1, depth, &mut 0)?;
            self.expect("<nl>")?;
            return Ok(expr);
        };
        Ok(Expr {
            span: self.span_from(start),
            kind,
        })
    }

    // Both recursive input (nested arrays, unary operators) and iterative
    // left folds (a+b+c, a.b.c) must fit the tree-depth budget.
    fn expr(&mut self, min: u8, depth: u8, parent: &mut u8) -> Result<Expr> {
        self.limit(depth)?;
        let mut height = 0;
        let start = self.token().span.start;
        let first = self.atom(depth + 1, &mut height)?;
        let mut lhs = Expr {
            span: self.span_from(start),
            kind: first,
        };
        let mut last = 0;
        loop {
            let token = self.token();
            let prec = match token.text {
                "or" => 1,
                "and" => 2,
                "==" | "!=" => 3,
                "<" | ">" | "<=" | ">=" => 4,
                "+" | "-" => 5,
                "*" | "/" | "%" => 6,
                "." | "[" | "(" => 8,
                _ => break,
            };
            if prec < min {
                break;
            }
            if matches!(prec, 3 | 4) && prec == last {
                return self.fail("comparison operators at the same precedence require parentheses or separate conditions");
            }
            last = prec;
            height += 1;
            self.limit(height)?;
            self.cursor += 1;
            let left = Box::new(lhs);
            let kind = match token.text {
                "." => Kind::Member(
                    left,
                    if self.take("fold") {
                        "fold".into()
                    } else {
                        self.name()?
                    },
                ),
                "[" => {
                    let mut bound = |p: &mut Self| p.expr(1, depth + 1, &mut height).map(Box::new);
                    let start = (self.token().text != "..")
                        .then(|| bound(self))
                        .transpose()?;
                    let kind = if self.take("..") {
                        let end = (self.token().text != "]")
                            .then(|| bound(self))
                            .transpose()?;
                        Kind::Slice(left, start, end)
                    } else {
                        Kind::Index(left, start.unwrap())
                    };
                    self.expect("]")?;
                    kind
                }
                "(" => {
                    let args = self.list(")", |p| {
                        let name =
                            if p.token().tag == Tag::Name && p.tokens[p.cursor + 1].text == "=" {
                                let key = p.identifier()?;
                                p.expect("=")?;
                                Some(key)
                            } else {
                                None
                            };
                        Ok(Argument {
                            label: name,
                            value: p.expr(1, depth + 1, &mut height)?,
                        })
                    })?;
                    Kind::Call(left, args)
                }
                op => {
                    let rhs = self.expr(prec + 1, depth + 1, &mut height)?;
                    Kind::Binary(
                        left,
                        match op {
                            "and" => "&&",
                            "or" => "||",
                            other => other,
                        }
                        .to_owned(),
                        Box::new(rhs),
                    )
                }
            };
            lhs = Expr {
                span: self.span_from(start),
                kind,
            };
        }
        self.limit(height)?;
        *parent = (*parent).max(height + 1);
        Ok(lhs)
    }

    fn atom(&mut self, depth: u8, height: &mut u8) -> Result<Kind> {
        let token = self.token();
        match token.tag {
            Tag::Name => return self.name().map(Kind::Name),
            Tag::String => return self.string().map(Kind::String),
            Tag::Number => {
                self.cursor += 1;
                return Ok(Kind::Number(token.text.into()));
            }
            Tag::Eof => return self.fail("expected an expression at end of file"),
            Tag::Symbol => (),
        }
        match token.text {
            "true" | "false" => {
                self.cursor += 1;
                Ok(Kind::Bool(token.text == "true"))
            }
            "-" | "not" => {
                self.cursor += 1;
                let child = self.expr(7, depth, height)?;
                Ok(Kind::Unary(
                    if token.text == "not" {
                        "!".into()
                    } else {
                        "-".into()
                    },
                    Box::new(child),
                ))
            }
            "[" => {
                self.cursor += 1;
                self.list("]", |p| p.expr(1, depth, height))
                    .map(Kind::Array)
            }
            "(" => {
                self.cursor += 1;
                let first = self.expr(1, depth, height)?;
                if self.take(")") {
                    return Ok(Kind::Parens(Box::new(first)));
                }
                self.expect(",")?;
                if self.token().text == ")" {
                    return self.fail("tuples require at least two elements");
                }
                let mut items = vec![first];
                items.extend(self.list(")", |p| p.expr(1, depth, height))?);
                Ok(Kind::Tuple(items))
            }
            _ => self
                .fail("expected an expression")
                .map_err(|e| e.with_kind(crate::diagnostic::DiagnosticKind::Delimiter)),
        }
    }
}
