//! Source tree. Spans refer to original UTF-8 bytes, including a possible BOM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct File {
    pub imports: Vec<Import>,
    pub inputs: Vec<Input>,
    pub types: Vec<Declaration>,
    pub functions: Vec<Function>,
    pub entry: Option<Entry>,
}
#[derive(Debug, Clone)]
pub struct Entry {
    pub bindings: Vec<Stmt>,
    pub emits: Vec<Emit>,
}
#[derive(Debug, Clone)]
pub struct Emit {
    pub name: Option<String>,
    pub span: Span,
    pub expr: Expr,
}
#[derive(Debug, Clone)]
pub struct Import {
    /// All bindings on the same logical declaration share this span.
    pub span: Span,
    pub path_span: Span,
    pub name_span: Span,
    pub alias_span: Span,
    pub alias: String,
    /// A source module may resolve to a directory of submodules instead.
    pub member: Option<String>,
    pub path: String,
}
#[derive(Debug, Clone)]
pub struct Input {
    pub span: Span,
    pub name: String,
    pub ty: Identifier,
    pub default: Expr,
}
#[derive(Debug, Clone)]
pub struct Function {
    pub span: Span,
    pub public: bool,
    pub name: String,
    pub generics: Vec<String>,
    pub params: Vec<Parameter>,
    pub result: Type,
    pub body: Expr,
}
#[derive(Debug, Clone)]
pub struct Parameter {
    pub name: String,
    pub name_span: Span,
    pub ty: Type,
    pub default: Option<Expr>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identifier {
    pub text: String,
    pub span: Span,
}
#[derive(Debug, Clone)]
pub struct Argument {
    pub label: Option<Identifier>,
    pub value: Expr,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Named(Identifier, Vec<Type>),
    Array(Box<Type>),
    Tuple(Vec<Type>),
}
#[derive(Debug, Clone)]
pub struct Block {
    pub statements: Vec<Stmt>,
    pub result: Expr,
}
#[derive(Debug, Clone)]
pub enum Stmt {
    Let(String, Expr),
    Require(Expr, String),
}
#[derive(Debug, Clone)]
pub struct Declaration {
    pub span: Span,
    pub name: String,
    pub generics: Vec<String>,
    pub data: Data,
}
#[derive(Debug, Clone)]
pub enum Data {
    Record(Vec<(String, Type)>),
    Choice(Vec<(String, Vec<Type>)>),
}
#[derive(Debug, Clone)]
pub struct Arm {
    pub span: Span,
    pub name: String,
    pub params: Vec<String>,
    pub body: Expr,
}
#[derive(Debug, Clone)]
pub struct Expr {
    pub span: Span,
    pub kind: Kind,
}
#[derive(Debug, Clone)]
pub enum Kind {
    Name(String),
    Number(String),
    String(String),
    Bool(bool),
    Array(Vec<Expr>),
    Block(Box<Block>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Match(Box<Expr>, Vec<Arm>),
    For(Box<Producer>),
    Tuple(Vec<Expr>),
    Parens(Box<Expr>),
    Unary(String, Box<Expr>),
    Binary(Box<Expr>, String, Box<Expr>),
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Slice(Box<Expr>, Option<Box<Expr>>, Option<Box<Expr>>),
    Call(Box<Expr>, Vec<Argument>),
}
#[derive(Debug, Clone)]
pub struct Producer {
    pub name: String,
    pub source: Expr,
    pub end: Option<Expr>,
    pub state: Option<(String, Expr)>,
    pub body: Expr,
}
#[derive(Debug)]
pub struct Error {
    pub(crate) kind: Option<Box<crate::diagnostic::DiagnosticKind>>,
    pub span: Span,
    pub message: String,
}
