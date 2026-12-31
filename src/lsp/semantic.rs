//! Semantic tokens supplement TextMate. Keep literals, comments and punctuation
//! in the grammar, and use the compiler's declarations for identifier roles.
use super::features;
use crate::ast::{Data, Import, Span};
use crate::syntax::lexer::{TOKEN_LIMIT, Tag, Token, lex, marks};
use crate::{check, loader::Program, pm};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const TYPES: &[&str] = &[
    "namespace",
    "type",
    "typeParameter",
    "struct",
    "enum",
    "enumMember",
    "parameter",
    "variable",
    "property",
    "function",
    "keyword",
];
const DECL: usize = 1;
const READONLY: usize = 2;
const LIBRARY: usize = 4;
type Role = (&'static str, usize);

pub(super) fn legend() -> Value {
    json!({"tokenTypes": TYPES, "tokenModifiers": ["declaration", "readonly", "defaultLibrary"]})
}

pub(super) fn tokens(source: &str, program: Option<&Program>, pm: bool) -> Value {
    let words = scan(source, pm);
    let mut roles = vec![None; words.len()];
    if pm {
        mark_pm(source, &words, &mut roles);
    } else {
        mark_pf(source, &words, program, &mut roles);
    }

    // Both deltas are relative to the previous token's *start*. Visiting only
    // the intervening text keeps conversion to UTF-16 linear on long lines.
    let mut previous = usize::from(source.starts_with('\u{feff}')) * 3;
    let mut data = Vec::new();
    for (word, role) in words.iter().zip(roles) {
        let Some((kind, flags)) = role else { continue };
        let gap = &source[previous..word.span.start];
        let lines = gap.bytes().filter(|&b| b == b'\n').count();
        let units = gap.rsplit('\n').next().unwrap().encode_utf16().count();
        let length = word.text.encode_utf16().count();
        let index = TYPES.iter().position(|&k| k == kind).unwrap();
        data.extend([lines, units, length, index, flags]);
        previous = word.span.start;
    }
    json!({"data":data})
}

pub(super) fn scan(source: &str, pm: bool) -> Vec<Token<'_>> {
    let scan = if pm { marks } else { lex };
    if let Ok(mut words) = scan(source) {
        words.pop(); // EOF
        return words;
    }
    // Neither language allows multiline string literals. Isolate a broken
    // literal or numeric suffix to its line instead of clearing the document.
    let mut words = vec![];
    let mut start = 0;
    for physical in source.split_inclusive('\n') {
        let line = physical.trim_end_matches(['\r', '\n']);
        if let Ok(mut row) = scan(line).or_else(|e| scan(&line[..e.span.start])) {
            row.pop();
            if words.len() + row.len() > TOKEN_LIMIT {
                break;
            }
            for mut word in row {
                word.span.start += start;
                word.span.end += start;
                words.push(word);
            }
        }
        start += physical.len();
    }
    words
}

#[derive(Default)]
struct Names<'a> {
    global: HashMap<&'a str, Role>,
    builtins: HashSet<(&'a str, &'a str)>,
    imports: HashMap<&'a str, usize>,
    exports: HashMap<(usize, &'a str), Role>,
    locals: HashMap<&'a str, Vec<(Span, Role)>>,
}

impl<'a> Names<'a> {
    fn collect(program: Option<&'a Program>) -> Self {
        let mut names = Self::default();
        for builtin in check::BUILTINS {
            let (module, name) = (builtin.module, builtin.name);
            if module.is_empty() {
                names.global.insert(name, ("function", LIBRARY));
            } else {
                names.global.insert(module, ("namespace", LIBRARY));
                names.builtins.insert((module, name));
            }
        }
        let Some(p) = program else { return names };
        let main = &p.modules[0];
        if let Some(&id) = main.imports.get("__prelude") {
            for f in &p.modules[id].file.functions {
                if f.public {
                    names.global.insert(&f.name, ("function", LIBRARY));
                }
            }
        }
        for (alias, &id) in &main.imports {
            if alias == "__prelude" {
                continue;
            }
            names.imports.insert(alias, id);
            let flags = if p.modules[id].bundled { LIBRARY } else { 0 };
            names.global.insert(alias, ("namespace", flags));
        }
        // The same module may supply both qualified and unqualified names.
        let mut indexed = HashSet::new();
        for id in names
            .imports
            .values()
            .copied()
            .chain(main.items.values().map(|v| v.0))
        {
            if indexed.insert(id) {
                let m = &p.modules[id];
                let flags = if m.bundled { LIBRARY } else { 0 };
                declarations(&m.file, |name, kind| {
                    if !name.starts_with('_') {
                        names.exports.insert((id, name), (kind, flags));
                    }
                });
            }
        }
        for (alias, (id, name)) in &main.items {
            if let Some(&role) = names.exports.get(&(*id, name)) {
                names.global.insert(alias, role);
            }
        }
        declarations(&main.file, |name, kind| {
            names.global.insert(name, (kind, 0));
        });
        names
    }

    fn local(&self, word: Token<'_>) -> Option<Role> {
        let scopes = self.locals.get(word.text)?;
        let i = scopes.partition_point(|(s, _)| s.start <= word.span.start);
        let (scope, role) = scopes.get(i.checked_sub(1)?)?;
        (word.span.end <= scope.end).then_some(*role)
    }

    fn member(&self, receiver: &str, name: &str) -> Role {
        if let Some(&id) = self.imports.get(receiver)
            && let Some(&role) = self.exports.get(&(id, name))
        {
            return role;
        }
        if self.builtins.contains(&(receiver, name)) {
            return ("function", LIBRARY);
        }
        ("property", 0)
    }
}

fn imports(
    words: &[Token<'_>],
    roles: &mut [Option<Role>],
    bindings: &[Import],
    names: &Names<'_>,
) {
    let mut previous = None;
    for import in bindings {
        let index = |at| words.partition_point(|w| w.span.start < at);
        // A from-clause shares its path among the items in parentheses.
        let path = import.path_span;
        if previous != Some(path) {
            let start = index(path.start);
            let end = index(path.end);
            let flags = if import.path.starts_with('@') {
                LIBRARY
            } else {
                0
            };
            for i in start..end {
                if words[i].tag == Tag::Name {
                    roles[i] = Some(("namespace", flags));
                }
            }
            previous = Some(path);
        }
        let (kind, flags) = names
            .global
            .get(import.alias.as_str())
            .copied()
            .unwrap_or(("namespace", 0));
        for (span, modifier) in [(import.name_span, 0), (import.alias_span, DECL)] {
            let i = index(span.start);
            if words.get(i).is_some_and(|w| w.span == span) {
                roles[i] = Some((kind, flags | modifier));
            }
        }
    }
}

fn declarations<'a>(file: &'a crate::ast::File, mut add: impl FnMut(&'a str, &'static str)) {
    for f in &file.functions {
        add(&f.name, "function");
    }
    for d in &file.types {
        match &d.data {
            Data::Record(_) => add(&d.name, "struct"),
            Data::Choice(variants) => {
                add(&d.name, "enum");
                for (name, _) in variants {
                    add(name, "enumMember");
                }
            }
        }
    }
}

// The AST owns declaration boundaries. The lexer supplies the individual
// identifier spans inside a type or function signature.
fn header(
    words: &[Token<'_>],
    roles: &mut [Option<Role>],
    span: Span,
    generics: &[String],
    kind: &'static str,
) {
    let first = words.partition_point(|w| w.span.start < span.start);
    let end = words.partition_point(|w| w.span.start < span.end);
    let name = first + usize::from(kind != "function");
    if name >= end {
        return;
    }
    roles[name] = Some((kind, DECL));
    let generics: HashSet<_> = generics.iter().map(String::as_str).collect();
    let mut declaring = !generics.is_empty();
    for i in name + 1..end {
        let w = words[i];
        if w.text == "]" {
            declaring = false;
        }
        if w.tag != Tag::Name {
            continue;
        }
        if kind == "enum" && matches!(words[i - 1].text, "=" | "|") {
            roles[i] = Some(("enumMember", DECL));
        } else if words.get(i + 1).is_some_and(|w| w.text == ":") {
            roles[i] = Some((
                if kind == "struct" {
                    "property"
                } else {
                    "parameter"
                },
                DECL | READONLY,
            ));
        } else if generics.contains(w.text) && words[i - 1].text != "." {
            roles[i] = Some(("typeParameter", if declaring { DECL } else { 0 }));
        }
    }
}

fn mark_pf<'a>(
    source: &'a str,
    words: &[Token<'a>],
    program: Option<&'a Program>,
    roles: &mut [Option<Role>],
) {
    let mut names = Names::collect(program);
    if let Some(p) = program {
        let main = &p.modules[0];
        // Completion can repair the last expression or use only a prefix.
        // Never emit a range from this synthetic source.
        let prefix = source
            .bytes()
            .zip(main.source.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let parsed;
        let original = if prefix == source.len() && prefix == main.source.len() {
            words
        } else {
            parsed = scan(&main.source, false);
            &parsed
        };
        let count = main
            .file
            .imports
            .partition_point(|item| item.span.end <= prefix);
        imports(words, roles, &main.file.imports[..count], &names);
        for d in &main.file.types {
            if d.span.end <= prefix {
                let kind = if matches!(d.data, Data::Record(_)) {
                    "struct"
                } else {
                    "enum"
                };
                header(words, roles, d.span, &d.generics, kind);
            }
        }
        for f in &main.file.functions {
            if f.body.span.start <= prefix {
                let span = Span {
                    start: f.span.start,
                    end: f.body.span.start,
                };
                header(words, roles, span, &f.generics, "function");
            }
        }
        for (token, scope, _) in features::bindings(original, Some(p)) {
            if token.span.end > prefix {
                continue;
            }
            let i = words.partition_point(|w| w.span.start < token.span.start);
            if words.get(i).is_none_or(|w| w.span != token.span) {
                continue;
            }
            let kind = if words.get(i + 1).is_some_and(|w| w.text == ":") {
                "parameter"
            } else {
                "variable"
            };
            roles[i] = Some((kind, DECL | READONLY));
            names
                .locals
                .entry(token.text)
                .or_default()
                .push((scope, (kind, READONLY)));
        }
        for scopes in names.locals.values_mut() {
            scopes.sort_unstable_by_key(|(scope, _)| scope.start);
        }
    }
    let mut depth = 0usize;
    for (i, &word) in words.iter().enumerate() {
        match word.text {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            _ => (),
        }
        let prev = i.checked_sub(1).map_or("", |j| words[j].text);
        let next = words.get(i + 1).map_or("", |w| w.text);
        let name = word.text;
        if roles[i].is_some() || !(word.tag == Tag::Name || prev == "." && name == "fold") {
            continue;
        }
        let role = if matches!(prev, "import" | "from" | "as") {
            names.global.entry(name).or_insert(("namespace", 0));
            (
                "namespace",
                if prev == "from" || next == "." || next == "as" {
                    0
                } else {
                    DECL
                },
            )
        } else if prev == "." {
            let receiver = if i >= 2 && matches!(roles[i - 2], Some(("namespace", _))) {
                words[i - 2].text
            } else {
                ""
            };
            names.member(receiver, name)
        } else if prev == "type" {
            ("type", DECL)
        } else if prev == "emit" && next == "=" {
            ("property", DECL | READONLY)
        } else if next == "=" && depth > 0 {
            ("parameter", 0)
        } else if next == ":" {
            ("parameter", DECL | READONLY)
        } else if next == "=" || prev == "for" {
            ("variable", DECL | READONLY)
        } else if next == "."
            && words.get(i + 3).is_some_and(|w| w.text == "(")
            && names.builtins.contains(&(name, words[i + 2].text))
        {
            // A parameter can share a built-in module's name. A direct
            // qualified call still resolves through the module.
            ("namespace", LIBRARY)
        } else if next != "("
            && let Some(local) = names.local(word)
        {
            local
        } else if let Some(&role) = names.global.get(name) {
            role
        } else if check::is_type(name) {
            ("type", LIBRARY)
        } else if next == "(" {
            ("function", 0)
        } else {
            ("variable", 0)
        };
        roles[i] = Some(role);
    }
}

// PM words are contextual. In "export pdf from pdf.art" neither "pdf" is a
// file format and "art" is a group reference, even though it is a category too.
fn mark_pm(source: &str, words: &[Token<'_>], roles: &mut [Option<Role>]) {
    let mut block = "";
    let mut start = 0;
    for row in pm::rows(source, words) {
        let field = row[0].text;
        let indented = !pm::top(source, row[0]);
        if !indented {
            block = field;
        }
        for (i, t) in row.iter().enumerate() {
            if !matches!(t.tag, Tag::Name | Tag::String) {
                continue;
            }
            roles[start + i] = match (indented, block, i) {
                (false, _, 0) if pm::DECLARATIONS.contains(&field) => Some(("keyword", 0)),
                (false, _, _) => match pm::role(source, row, i) {
                    "entry" => Some(("namespace", if field == "entry" { DECL } else { 0 })),
                    "profile" => Some(("variable", READONLY | DECL)),
                    "export" => Some(("variable", DECL)),
                    "group" => Some(("property", READONLY)),
                    _ if field == "export" && i == 2 && t.text == "from" => Some(("keyword", 0)),
                    _ => None,
                },
                (true, "entry", 0) => Some(("parameter", 0)),
                (true, "typst", 0) if matches!(field, "inputs" | "fonts") => Some(("keyword", 0)),
                (true, "export", 0) if pm::EXPORT_FIELDS.contains(&field) => Some(("keyword", 0)),
                (true, "export", _) => match (field, i) {
                    ("take", _) if pm::CATEGORIES.contains(&t.text) => {
                        Some(("enumMember", LIBRARY))
                    }
                    ("format", 1) if pm::FORMATS.contains(&t.text) => Some(("enumMember", LIBRARY)),
                    ("files", 1) if matches!(t.text, "group" | "item") => {
                        Some(("enumMember", LIBRARY))
                    }
                    ("take", _) | ("map" | "part", 1) | ("format", 2) => {
                        Some(("variable", READONLY))
                    }
                    ("map", _) if pm::MAP_FIELDS.contains(&t.text) => Some(("property", 0)),
                    _ => None,
                },
                _ => None,
            };
        }
        start += row.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader;
    use std::path::Path;

    // Read the protocol deltas back from the actual buffer, not from a
    // repaired AST. This also detects overlaps and invalid UTF-16 boundaries.
    fn decode(source: &str, program: Option<&Program>, pm: bool) -> Vec<(String, Role)> {
        let result = tokens(source, program, pm);
        let data: Vec<usize> = serde_json::from_value(result["data"].clone()).unwrap();
        let (encoded, tail) = data.as_chunks::<5>();
        assert!(tail.is_empty());
        let lines: Vec<Vec<u16>> = source
            .trim_start_matches('\u{feff}')
            .lines()
            .map(|s| s.encode_utf16().collect())
            .collect();
        let (mut line, mut col, mut end) = (0, 0, 0);
        encoded
            .iter()
            .map(|t| {
                if t[0] > 0 {
                    col = 0;
                    end = 0;
                }
                line += t[0];
                col += t[1];
                assert!(col >= end && t[2] > 0);
                end = col + t[2];
                let text = String::from_utf16(&lines[line][col..end]).unwrap();
                (text, (TYPES[t[3]], t[4]))
            })
            .collect()
    }

    fn fixture(path: &str) -> Vec<(String, Role)> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(path);
        let p = loader::load_document(&path, None, &HashMap::new()).unwrap();
        decode(&p.modules[0].source, Some(&p), false)
    }

    fn roles(items: &[(String, Role)], name: &str) -> Vec<Role> {
        items
            .iter()
            .filter_map(|(n, r)| (n == name).then_some(*r))
            .collect()
    }

    #[test]
    fn aliases_types_generics_variants_and_scoped_bindings() {
        let main = fixture("samples/decals/main.pf");
        let aliases = roles(&main, "grid");
        assert_eq!(aliases[0], ("namespace", DECL));
        assert!(
            aliases[1..aliases.len() - 1]
                .iter()
                .all(|&r| r == ("namespace", 0))
        );
        assert_eq!(aliases.last(), Some(&("function", 0))); // grid.grid(...)
        assert_eq!(roles(&main, "Cell"), [("struct", 0); 4]);
        assert_eq!(roles(&main, "none"), [("enumMember", 0)]);
        assert_eq!(roles(&main, "front"), [("parameter", 0)]);
        assert_eq!(
            roles(&main, "ink"),
            [("parameter", DECL | READONLY), ("parameter", READONLY)]
        );
        assert_eq!(roles(&main, "color"), [("namespace", LIBRARY)]);
        assert_eq!(roles(&main, "black"), [("function", LIBRARY)]);
        let grid = fixture("samples/decals/grid.pf");
        assert_eq!(roles(&grid, "Maybe"), [("enum", DECL), ("enum", 0)]);
        assert_eq!(
            roles(&grid, "A"),
            [("typeParameter", DECL), ("typeParameter", 0)].repeat(2)
        );
        assert_eq!(
            roles(&grid, "some"),
            [("enumMember", DECL), ("enumMember", 0)]
        );
        assert_eq!(
            roles(&grid, "t"),
            [("variable", DECL | READONLY), ("variable", READONLY)]
        );
        assert_eq!(
            roles(&grid, "value"),
            [("property", DECL | READONLY), ("property", 0)]
        );
        let fold = fixture("fold.pf");
        assert_eq!(roles(&fold, "rect"), [("function", 0); 2]);
        assert_eq!(roles(&fold, "fold"), [("function", LIBRARY)]);
        assert_eq!(roles(&fold, "mark"), [("parameter", 0)]);
    }

    #[test]
    fn incomplete_expressions_keep_original_utf16_ranges_and_known_members() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edit.pf");
        let prefix = "\u{feff}input w: Length = 5mm\r\nlabel = \"🖨️\" + text(w)\r\n";
        let recovered = format!("{prefix}emit []");
        let p = loader::load_document(&path, None, &HashMap::from([(path.clone(), recovered)]))
            .unwrap();
        let source = format!("{prefix}x = draw.fill\r\ny = \"open\r\nz = draw.fake(");
        let items = decode(&source, Some(&p), false);
        assert_eq!(
            roles(&items, "w"),
            [("parameter", DECL | READONLY), ("parameter", READONLY)]
        );
        assert_eq!(roles(&items, "draw"), [("namespace", LIBRARY); 2]);
        assert_eq!(roles(&items, "fill"), [("function", LIBRARY)]);
        assert_eq!(roles(&items, "y"), [("variable", DECL | READONLY)]);
        assert_eq!(roles(&items, "fake"), [("property", 0)]);
        assert!(roles(&items, "emit").is_empty());
        assert!(decode("", None, false).is_empty());
    }

    #[test]
    fn parameter_and_module_can_share_a_spelling() {
        let source = "type Swatch(rgb: Color)\npair(color: Swatch): (Color, Color) = (color.rgb, color.rgb(\"#123456\"))";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("swatch.pf");
        let p = loader::load_document(&path, None, &HashMap::from([(path.clone(), source.into())]))
            .unwrap();
        check::check(&p).unwrap();
        let items = decode(source, Some(&p), false);
        assert_eq!(
            roles(&items, "color"),
            [
                ("parameter", DECL | READONLY),
                ("parameter", READONLY),
                ("namespace", LIBRARY)
            ]
        );
        assert_eq!(
            roles(&items, "rgb"),
            [
                ("property", DECL | READONLY),
                ("property", 0),
                ("function", LIBRARY)
            ]
        );
    }

    #[test]
    fn pm_keywords_can_also_be_keys() {
        let source = "\u{feff}entry pdf \"card.pf\"\r\n  format = 2\r\nexport pdf from pdf.art\r\n  format pdf\r\n  take art\r\n  map cut layer \"蓝🟦\" spot \"Die\"";
        let items = decode(source, None, true);
        assert_eq!(
            roles(&items, "pdf"),
            [
                ("namespace", DECL),
                ("variable", DECL),
                ("namespace", 0),
                ("enumMember", LIBRARY)
            ]
        );
        assert_eq!(roles(&items, "format"), [("parameter", 0), ("keyword", 0)]);
        assert_eq!(
            roles(&items, "art"),
            [("property", READONLY), ("enumMember", LIBRARY)]
        );
        assert_eq!(roles(&items, "spot"), [("property", 0)]);
        assert!(items.iter().all(|(word, _)| !word.starts_with('"')));
    }
}
