use super::*;

#[test]
fn missing_newline_points_at_the_next_token() {
    let src = "width = 100mm emit []";
    let err = parse(src).unwrap_err();
    assert_eq!(&src[err.span.start..err.span.end], "emit");
    assert!(err.message.contains("line"));
}

#[test]
fn utf8_offsets_keep_bom_and_line_breaks() {
    for prefix in ["", "\u{feff}"] {
        for newline in ["\n", "\r\n"] {
            let src = format!("{prefix}// Color{newline}label = \"♣\"{newline}emit [label]");
            let expr = parse(&src).unwrap().entry.unwrap().emits.remove(0).expr;
            assert_eq!(&src[expr.span.start..expr.span.end], "[label]");
            let invalid = src.replace("[label]", "\"♣\" @");
            let err = parse(&invalid).unwrap_err();
            assert_eq!(err.span.start, invalid.find('@').unwrap());
            assert_eq!(&invalid[err.span.start..err.span.end], "@");
        }
    }
}

fn value(text: &str) -> Result<Kind> {
    Ok(parse(&format!("emit {text}"))?
        .entry
        .unwrap()
        .emits
        .remove(0)
        .expr
        .kind)
}

#[test]
fn literals_are_unescaped_without_converting_numbers() {
    let Kind::String(text) = value(r#""pine//leaf\\\n\r\t\"""#).unwrap() else {
        panic!()
    };
    assert_eq!(text, "pine//leaf\\\n\r\t\"");
    for numeric in [
        "0",
        "0.00",
        "1.2e-7mm",
        "2E+2deg",
        "9pt",
        "9007199254740993",
    ] {
        assert!(matches!(value(numeric),Ok(Kind::Number(n)) if n==numeric));
    }
    for bad in [
        ".5", "1.", "01", "1e", "0.1e+", "1.2mmfoo", "2in", "3mm4", "4 pt", "1_0", "\"a\nb\"",
        "\"a\\q\"", "\"abc", "\"\\",
    ] {
        assert!(value(bad).is_err(), "{bad}");
    }
}

#[test]
fn precedence_and_associativity() {
    let Kind::Binary(left, plus, right) = value("8 / 4 / 2 + -g.at(a, x = 1,)[0].width").unwrap()
    else {
        panic!()
    };
    assert_eq!(plus, "+");
    let Kind::Binary(left, div, _) = left.kind else {
        panic!()
    };
    assert_eq!(div, "/");
    assert!(matches!(left.kind,Kind::Binary(_,ref op,_) if op=="/"));
    let Kind::Unary(minus, child) = right.kind else {
        panic!()
    };
    assert_eq!(minus, "-");
    let Kind::Member(base, field) = child.kind else {
        panic!()
    };
    assert_eq!(field, "width");
    let Kind::Index(call, _) = base.kind else {
        panic!()
    };
    let Kind::Call(_, args) = call.kind else {
        panic!()
    };
    assert!(args[0].label.is_none());
    assert_eq!(args[1].label.as_ref().unwrap().text, "x");
    assert!(matches!(value("not a or b and c == d < e"), Ok(Kind::Binary(_,op,_)) if op=="||"));
    for bad in [
        "a == b != c",
        "a < b <= c",
        "()",
        "(x,)",
        "[,]",
        "f(a,,b)",
        "a[]",
    ] {
        assert!(value(bad).is_err(), "{bad}");
    }
    assert!(matches!(value("(a < b) == (b > c)"), Ok(Kind::Binary(..))));
}

#[test]
fn module_and_entry_syntax() {
    let file = parse(
        r#"from .. import shapes as g
f(xs: [(Int,Bool,)],): Int =
  if xs[0][1]
    1
  else
    0"#,
    )
    .unwrap();
    assert!(file.entry.is_none());
    assert_eq!(file.imports[0].path, "../shapes.pf");
    assert!(file.functions[0].public);
    assert!(matches!(file.functions[0].params[0].ty, Type::Array(_)));
    assert!(parse("emit []").unwrap().entry.is_some());
    for bad in [
        "\u{feff}\u{feff}emit [];",
        " \u{feff}emit [];",
        "emit [];\r",
        "import std.draw;",
        "emit []\nemit []",
        "emit a = []\nemit []",
        "emit []\nemit b = []",
        "emit x = a\ny = x\nemit b = y",
        "emit a = xs[1..3..4]",
        "f(): Int =\n  if true\n    1",
        "f(): Int =\n  a = 3",
        "f(): Int =\n  a = 3\n a",
        "f(): Int =\n\ta",
        "f(a: Int = 1,b: Int): Int = a",
        "f(): (Int) = 1",
        "use \"g.pf\"",
        "emit a = [part(b, front: [])]",
        "emit x = [];",
        "let if = 2; emit [];",
        "let name=1;",
        "emit []; emit [];",
        "emit a = []; emit [];",
        "emit []; emit b = [];",
        "emit x = a; let y = x; emit b = y;",
        "emit a = xs[1..3..4];",
        "fn f() -> Int { if true { return 1; } }",
        "fn f() -> (Int) {return 1;}",
        "import \"g.pf\";",
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn python_imports_keep_source_ranges_and_local_names() {
    let source = "\u{feff}import geometry, tools.marks as m\r\nfrom ..layout import (\r\n  align as a,\r\n  pose,\r\n)\r\nfrom std.binding.saddle import order\r\n";
    let file = parse(source).unwrap();
    let select = |span: Span| &source[span.start..span.end];
    let [g, m, a, pose, order] = file.imports.as_slice() else {
        panic!()
    };
    assert_eq!(select(g.name_span), "geometry");
    assert_eq!(g.alias_span, g.name_span);
    assert_eq!(g.span, m.span);
    assert_eq!(select(m.path_span), "tools.marks");
    assert_eq!(select(m.name_span), "marks");
    assert_eq!(select(m.alias_span), "m");
    assert_eq!(m.path, "tools/marks.pf");
    assert_eq!(a.path, "../layout.pf");
    assert_eq!(select(a.path_span), "..layout");
    assert_eq!(a.member.as_deref(), Some("align"));
    assert_eq!(a.alias, "a");
    assert_eq!(a.span, pose.span);
    assert!(select(a.span).ends_with(')'));
    assert_eq!(order.path, "@binding/saddle.pf");
    assert_eq!(order.alias, "order");
    for invalid in [
        "use \"./old.pf\" as old\nemit []",
        "import .near",
        "import x,",
        "import x as",
        "from import x",
        "from x import ()",
        "from x import *",
        "from x import y,",
        "from x import y.z",
        "from x import (a,, b)",
        "x = 0\nimport y\nemit []",
    ] {
        assert!(parse(invalid).is_err(), "{invalid}");
    }
    let err = parse("from x import *").unwrap_err();
    assert_eq!(err.span, Span { start: 14, end: 15 });
}

#[test]
fn bound_recursive_input_and_iterative_postfix_chains() {
    for expr in [
        "f(".repeat(2048),
        "x+".repeat(2048),
        "x".to_owned() + &".y".repeat(2048),
        "[".repeat(2048),
        "not ".repeat(2048),
    ] {
        let err = value(&expr).unwrap_err();
        assert!(err.message.contains("nesting"));
    }
}

#[test]
fn layout_keeps_negative_elements_and_continuations_distinct() {
    let Kind::Array(items) =
        value("[\n  1 // c\n  -2\n  3 +\n    4\n  false or\n    true\n]").unwrap()
    else {
        panic!()
    };
    assert_eq!(items.len(), 4);
    assert!(matches!(items[1].kind, Kind::Unary(..)));
    assert!(matches!(items[2].kind, Kind::Binary(..)));
    assert!(value("1\n  + 2").is_err());
    assert!(value("1 and false").is_ok());
}
