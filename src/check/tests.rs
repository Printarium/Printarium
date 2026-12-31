use super::*;
use crate::{loader::Module, syntax};

fn program(source: &str) -> Program {
    let file = syntax::parse(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
    Program {
        root: PathBuf::new(),
        modules: vec![Module {
            path: PathBuf::from("main.pf"),
            bundled: false,
            source: source.to_owned(),
            file,
            imports: HashMap::new(),
            items: HashMap::new(),
        }],
    }
}

fn check_code(body: &str) -> Result<()> {
    check(&program(body))
}

#[test]
fn mixed_units_point_to_the_whole_expression() {
    let p = program("width = 100mm + 15deg\nemit []");
    let err = check(&p).unwrap_err();
    assert_eq!(err.start.line, 1);
    assert!(err.message.contains("Length") && err.message.contains("Angle"));
    assert_eq!(
        &p.modules[0].source[err.span.start..err.span.end],
        "100mm + 15deg"
    );
}

#[test]
fn invalid_type_and_argument_names_point_to_the_identifier() {
    for (source, spelling) in [
        ("f(s: [String]): Text = s[0]", "String"),
        ("f(m: Step): Mark = m", "Mark"),
        ("input n: Lenght = 2mm\nemit []", "Lenght"),
        ("f(b: Blank): Part = part(b, steps = [])", "steps"),
    ] {
        let span = check_code(source).unwrap_err().span;
        assert_eq!(&source[span.start..span.end], spelling);
    }
}

#[test]
fn positive_cases() {
    for src in [
        "a(i: Int): Real = b(i)\nb(i: Int): Real = math.real(i)",
        "f(p: Point): Size = (p[1], p[0])",
        "f(x: Int): Int =\n  if x == 0\n    y = 1\n    y\n  else\n    y = 2\n    y",
        "f(x: Length): Real = (2 * x - x / 2.0) / 3pt",
        "f(): Bool = not false and (true or \"a\" != \"b\")",
        r#"emit book = art.pages("main.typ")
emit back = art.pages("end.pdf")[..1]"#,
        "f(xs: [Graphic]): [Graphic] = reverse(xs[..]) + repeat(count = 2,value = xs[0])",
        "f(): [Layer] = [] + []",
        "f(): Int =\n  a = [] + [1] + []\n  len(xs = a)",
        "f(): Text = text(x = true) + text(0e0) + text(\"done\")",
        "f(): Point = art.svg(\"missing.svg\").ink_max",
        "f(): Graphic = art.typst(\"x.typ\", inputs = [\"a.typ\"], params = [(\"x\", text(1))])",
        "f(): Joint = paper.join(0, angle = 90deg, b = 1)",
        "f(b: Blank): Region = form.pose(b, [(0, 1, 45deg)]).region",
        r#"f(): Check = fit.contact(1, "base", 2)"#,
        "f(b: Blank, l: Layer, s: Step): Part = part(b, front = [l], marks = [s])",
        "f(b: Blank, s: Step): Part = instance(\"copy\", paper.add(part(b), marks = [s]))",
        "f(black: Text): Text = text(black)",
    ] {
        check_code(src).unwrap_or_else(|d| panic!("{src}: {d}"))
    }
}

#[test]
fn invalid_names_scopes_and_types() {
    for src in [
        "import m as draw",
        "f(f: Int, f: Int): Int = f",
        "f(): Int =\n  Color = 2\n  Color",
        "f(): Real = 1",
        "f(): Thing = 1",
        "f(): Int =\n  if 1\n    1\n  else\n    2",
        "f(): Int =\n  if false\n    n = 1\n    n\n  else\n    n",
        "f(a: Int): Int =\n  if true\n    a = 1\n    a\n  else\n    a",
        "f(): Int = n\nn = 1\nemit []",
        "f(): Int = f",
        "f(): Int = (f)()",
        "x = 1 + 2.0",
        "x = 3deg * 1deg",
        "x = 1 / 1mm",
        "x = [1] == [1]",
        "x = [true, 2]",
        "x = []",
        "x = len([])",
        "x = reverse((1,2))",
        "x = repeat(1, true)",
        "x = [1][..1mm]",
        "x = (1,2)[1..]",
        "x = text(2mm)",
        "x = black",
        "x = black()",
        "x = str(1)",
        "x = document(\"book.pdf\")",
        "x = fragment(\"title.typ\")",
        "f(s: String): Text = s",
        "f(s: Mark): Step = s",
        "f(b: Blank): Part = paper.part(b)",
        "f(p: Part): Part = paper.instance(p, \"copy\")",
        "f(b: Blank): Part = part(b, steps = [])",
        "f(p: Part): Part = paper.add(p, steps = [])",
        "x = (1,2)[2]",
        "i = 0\nx = (1, 2)[i]",
        "x = [1, 2][0.0]",
        "x = 1.5 % 1.0",
        "x = not 4",
        "x = 1.width",
        "x = maths.real(1)",
        "x = math.fake()",
        "x = math.sin(1.0)",
        "j = paper.join(0,1,0deg,a = 3)",
        "j = paper.join(a = 0,1,0deg)",
        "j = paper.join(a = 0,b = 1)",
        "j = paper.join(0, 1, 0deg, missing = 3)",
        "f(r: Region): Part = part([r])",
        "f(r: Region): Part = part(faces = [r])",
        "f(b: Blank): Part = part(b, joints = [])",
        "f(b: Blank): Part = part(b, checks = [1])",
        "f(b: Blank): Part = paper.sheet(b)",
        "f(b: Blank): Part = part(b, tracks = [])",
        r#"f(b: Blank, l: Layer): Part = part(b, front = [("ink", [l])])"#,
        "f(s: Sheet): Sheet = s",
        "f(c: Channel): Channel = c",
        "f(t: Track): Track = t",
        "f(b: Blank, s: Step): Part = part(b, front = [s])",
        "f(b: Blank, l: Layer): Part = part(b, marks = [l])",
        "f(b: Blank): Layer = b.layer",
        "f(g: Graphic): Region = g.region",
        "b = form.develop([], [], 1mm)",
        "b = form.fold([], thickness = 1deg)",
        "f(b: Blank): Blank = form.pose(b, [(0, 1, 1mm)])",
        "c = fit.contact(1, (0, 1))",
        "c = fit.contact(1, 0, 1)",
        "x = draw.fill([], \"#ffffff\")",
    ] {
        let source = if !src.starts_with("f(") && !src.starts_with("import ") {
            format!("{src}\nemit []")
        } else {
            src.to_string()
        };
        assert!(check_code(&source).is_err(), "accepted {source}");
    }
}

#[test]
fn reject_computed_or_conflicting_assets() {
    for expr in [
        r#"art.svg("x" + ".svg")"#,
        r#"art.svg("../x.svg")"#,
        r#"art.pages("book.svg")"#,
        r#"art.pages("book."+"typ")"#,
        r#"art.frame((1mm,1mm),[1])"#,
        r#"art.svg("x.svg").depth"#,
        r#"art.typst("x.typ", inputs = ["./x.typ"])"#,
        r#"art.typst("x.typ", inputs = ["A/x", "a/y"])"#,
        r#"art.typst("x.typ", inputs = ["a" + ".typ"])"#,
        r#"art.typst("x.typ", params = [("pieces",24)])"#,
    ] {
        let source = format!("value = {expr}\nemit []");
        assert!(check_code(&source).is_err(), "accepted {source}");
    }
}

#[test]
fn typst_main_extension_and_file_directory_roles_are_static() {
    for expr in [
        r#"art.typst("title.svg")"#,
        r#"art.typst(file = "TITLE.TYP")"#,
        r#"art.typst("title.typ", inputs = ["title.typ/sub.typ"])"#,
        r#"art.typst(inputs = ["title.typ/sub.typ"], file = "title.typ")"#,
        r#"art.svg("main.pf/icon.svg")"#,
    ] {
        let body = format!("x = {expr}\nemit []");
        let d = check_code(&body).unwrap_err();
        assert!(
            d.message.contains("extension") || d.message.contains("a file and a directory"),
            "{d}"
        );
    }
    check_code(
        r#"
x = art.typst("art/a.typ", inputs = ["art/picture.png"])
y = art.typst("art/a.typ", inputs = ["art/other.svg"])
emit []"#,
    )
    .unwrap();
}

#[test]
fn declared_inputs_include_assets_in_unexecuted_functions() {
    let mut p = program(
        r#"
unused(): Graphic = art.typst("../image.typ", inputs = ["titles.typ"])
emit []"#,
    );
    p.modules[0].path = "labels/title.pf".into();
    let paths = checked(&p, &HashMap::new()).unwrap().inputs;
    assert_eq!(paths.len(), 3);
    for name in ["labels/title.pf", "image.typ", "labels/titles.typ"] {
        assert!(paths.contains(&p.root.join(name)));
    }
}

#[test]
fn nested_bindings_cannot_grow_types_without_limit() {
    let mut body = "x0 = 1\n".to_owned();
    for i in 0..150 {
        body.push_str(&format!("x{} = [x{i}]\n", i + 1));
    }
    body.push_str("emit []");
    assert!(check_code(&body).unwrap_err().message.contains("budget"));
}

#[test]
fn output_errors_name_the_offending_group() {
    for (bad, span) in [
        ("emit body = []", "body"),
        ("emit other = [42]", "[42]"),
        ("emit other = [page, part]", "part"),
    ] {
        let src = format!(
            "page = art.frame((2mm, 3mm), [])\npart = part(paper.flat(page.size))\nemit body = [page]\n{bad}"
        );
        let d = check_code(&src).unwrap_err();
        assert_eq!(&src[d.span.start..d.span.end], span);
    }
}

#[test]
fn signatures_match_public_reference() {
    use std::collections::BTreeMap;
    fn insert(table: &mut BTreeMap<String, String>, signature: &str) {
        let (key, _) = signature.split_once('(').expect("function signature");
        let value = signature.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            table.insert(key.to_owned(), value).is_none(),
            "duplicate {key}"
        );
    }

    let mut expected = BTreeMap::new();
    for builtin in BUILTINS {
        let signature = builtin.signature();
        for (i, (name, _, required)) in builtin.parameters().enumerate() {
            assert_eq!(required, i < signature.required, "{}.{name}", builtin.name);
        }
        insert(&mut expected, &builtin.label());
    }
    let prelude = include_str!("../../library/prelude.pf");
    for f in syntax::parse(prelude).unwrap().functions {
        if f.public {
            let header = &prelude[f.span.start..f.body.span.start];
            insert(&mut expected, header.trim_end().strip_suffix('=').unwrap());
        }
    }

    // Signature blocks start each function in column one. Indented lines
    // continue that signature. Examples and type aliases have their own fences.
    let mut documented = BTreeMap::new();
    let reference = include_str!("../../docs/pf/standard-library.md");
    for block in reference.split("```").skip(1).step_by(2) {
        let Some(text) = block.strip_prefix("text") else {
            continue;
        };
        let mut signatures: Vec<String> = vec![];
        for line in text.lines().filter(|s| !s.is_empty()) {
            if line.starts_with(char::is_whitespace) {
                signatures.last_mut().unwrap().push_str(line);
            } else {
                signatures.push(line.to_owned());
            }
        }
        for signature in signatures {
            insert(&mut documented, &signature);
        }
    }
    for (key, signature) in &expected {
        assert_eq!(documented.get(key), Some(signature), "check {key}");
    }
    for key in documented.keys() {
        assert!(expected.contains_key(key), "obsolete signature for {key}");
    }
}

#[test]
fn nominal_generics_and_closed_choices() {
    let defs = "type Row[A](item: A)\ntype Other[A](item: A)\ntype Maybe[A] = none | some(A)\n";
    for good in [
        "get[A](r: Row[A]): A = r.item",
        "f[A](a: A): Maybe[A] = some(a)",
        "value[A](v: Maybe[A], other: A): A =\n  match v\n    none => other\n    some(x) => x",
        "v = [none, some(Row(2mm))]\nemit []",
        "f[A](x: A): [A] = append([], x)",
        "f(xs: [Length]): Length =\n  fold s = 0mm for x in xs\n    s + x",
    ] {
        check_code(&format!("{defs}{good}")).unwrap_or_else(|e| panic!("{good}: {e}"));
    }
    for bad in [
        "f(r: Row[Int]): Other[Int] = r",
        "bad[A](x: A): A = x + x",
        "bad[A](x: A): A = x.item",
        "f(x: Maybe[Int]): Int =\n  match x\n    some(v) => v",
        "f(x: Maybe[Int]): Int =\n  match x\n    some(v) => v\n    none => 0\n    none => 1",
        "f(x: Maybe[Int]): Int =\n  match x\n    some => 1\n    none => 0",
        "f(x: Maybe[Int]): Int =\n  match x\n    some(v) => v\n    none => false",
        "f(p: Point): Size = p",
        "f(p: Size): Point = p",
        "type Bad(child: [Bad])",
        "type Bad[A] = more(Next[A])\ntype Next[X](again: Bad[X])",
        "a(): Int = b()\nb(): Int = a()",
        "f(xs: [Length]): Int =\n  fold s = 0mm for x in xs\n    1",
        "f(xs: [Length]): Int =\n  require 2, \"no\"\n  1",
        "f(xs: [Length]): [Length] = append(xs, 1)",
    ] {
        assert!(
            check_code(&format!("{defs}{bad}")).is_err(),
            "accepted {bad}"
        );
    }
}
