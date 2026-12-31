//! Formatting over the same stdio transport used by editors.
use super::{Value, json, open, session, uri};

fn formatted(name: &str, text: &str, options: Value, selection: Option<Value>) -> String {
    let dir = tempfile::tempdir().unwrap();
    let doc = uri(&dir.path().join(name));
    let mut request = json!({"id":1,"method":"textDocument/formatting",
        "params":{"textDocument":{"uri":doc},"options":options}});
    if let Some(range) = selection {
        request["method"] = "textDocument/rangeFormatting".into();
        request["params"]["range"] = range;
    }
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&doc, text),
        request,
    ]);
    for key in [
        "documentFormattingProvider",
        "documentRangeFormattingProvider",
    ] {
        assert_eq!(replies[0]["result"]["capabilities"][key], true);
    }
    let edits = replies.last().unwrap()["result"].as_array().unwrap();
    let mut output = text.to_owned();
    for edit in edits.iter().rev() {
        let pos = |point: &Value| {
            let line = point["line"].as_u64().unwrap() as usize;
            let col = point["character"].as_u64().unwrap() as usize;
            let base = if line == 0 {
                usize::from(text.starts_with('\u{feff}')) * 3
            } else {
                text.match_indices('\n').nth(line - 1).unwrap().0 + 1
            };
            let row: Vec<_> = text[base..]
                .split(['\r', '\n'])
                .next()
                .unwrap()
                .encode_utf16()
                .collect();
            base + String::from_utf16(&row[..col]).unwrap().len()
        };
        let start = pos(&edit["range"]["start"]);
        let end = pos(&edit["range"]["end"]);
        output.replace_range(start..end, edit["newText"].as_str().unwrap());
    }
    assert!(edits.is_empty() || output != text, "redundant format edits");
    output
}

#[test]
fn pf_layout_preserves_implicit_commas_and_literal_spelling() {
    let raw = "\u{feff}input w:Length=-1E-2mm\r\n\r\nf [T] ( x:T ) :T=x\r\nitems=for i in 0 .. 3\r\n      [\r\n-point( w,- 2mm ).x // 🧭  keep\r\n     -w\r\n      ]\r\ntextOnly=\"🌲 // +  \\\"\" // keep   me\r\nemit cards=[part( stock\r\nfront=[a,b[0 .. 1]]\r\n)]";
    let expected = "\u{feff}input w: Length = -1E-2mm\r\n\r\nf[T](x: T): T = x\r\nitems = for i in 0..3\r\n  [\r\n    -point(w, -2mm).x // 🧭  keep\r\n    -w\r\n  ]\r\ntextOnly = \"🌲 // +  \\\"\" // keep   me\r\nemit cards = [part(stock\r\n  front = [a, b[0..1]]\r\n)]\r\n";
    let options = json!({"tabSize":2,"insertSpaces":false,"insertFinalNewline":true});
    let after = formatted("sheet.pf", raw, options.clone(), None);
    assert_eq!(after, expected);
    assert_eq!(formatted("sheet.pf", &after, options, None), after);
}

#[test]
fn pm_handles_hyphens_arrays_and_partial_indents() {
    let raw = "entry   Card \"my card.pf\"   \n    a=-3mm\n    b=2\ntypst \"book.typ\"\n   inputs[\"a.typ\" ,\"b.typ\"]\n\nexport   art-work from  Card . pages\n    map   cut layer \"Label  // ✨\"\n\n";
    let expected = "entry Card \"my card.pf\"\n\ta = -3mm\n\tb = 2\ntypst \"book.typ\"\n\tinputs [\"a.typ\", \"b.typ\"]\n\nexport art-work from Card.pages\n\tmap cut layer \"Label  // ✨\"\n";
    let options = json!({"tabSize":4,"insertSpaces":false,"trimTrailingWhitespace":true,"trimFinalNewlines":true});
    let after = formatted("Printarium.pm", raw, options.clone(), None);
    assert_eq!(after, expected);
    assert_eq!(formatted("Printarium.pm", &after, options, None), after);
    let selection = json!({"start":{"line":1,"character":0},"end":{"line":2,"character":0}});
    assert_eq!(
        formatted("Printarium.pm", raw, json!({"tabSize":2}), Some(selection)),
        raw.replace("a=-", "a = -")
    );
}

#[test]
fn selection_respects_scope_and_utf16_boundaries() {
    let source = "f(n:Int):Int=\n      a=n- -1\n      a* 2\nt=\"🖨️  +\"+\"end\"\nemit []";
    let selection = json!({"start":{"line":1,"character":0},"end":{"line":2,"character":0}});
    assert_eq!(
        formatted("x.pf", source, json!({"tabSize":2}), Some(selection)),
        source.replace("a=n-", "a = n -")
    );
    let start = "t=\"🖨️  +\"".encode_utf16().count();
    let selection =
        json!({"start":{"line":3,"character":start},"end":{"line":3,"character":start+6}});
    assert_eq!(
        formatted("x.pf", source, json!({}), Some(selection)),
        source.replace("\"+\"", "\" + \"")
    );
}

#[test]
fn malformed_files_are_left_alone() {
    for (name, text) in [
        ("sheet.pf", "x =  [\nemit []"),
        ("Printarium.pm", "entry  A \"oops"),
    ] {
        assert_eq!(formatted(name, text, json!({}), None), text);
    }
}

#[test]
fn respects_end_of_line_options_and_mixed_line_endings() {
    let options = json!({"trimTrailingWhitespace":false, "trimFinalNewlines":true});
    for ending in ["\n\r\n", "\r\n\n"] {
        let raw = format!("emit[]  {ending}");
        let expected = format!("emit []  {}", ending.split_inclusive('\n').next().unwrap());
        assert_eq!(formatted("mixed.pf", &raw, options.clone(), None), expected);
    }
}

#[test]
fn existing_multiline_examples_follow_the_same_style() {
    for (name, source) in [
        ("box.pf", include_str!("../fixtures/box.pf")),
        ("sides.pf", include_str!("../fixtures/sides.pf")),
        (
            "grid.pf",
            include_str!("../fixtures/samples/decals/grid.pf"),
        ),
        ("saddle.pf", include_str!("../../library/binding/saddle.pf")),
        (
            "Printarium.pm",
            include_str!("../fixtures/samples/decals/Printarium.pm"),
        ),
    ] {
        let options = json!({"tabSize":2,"insertSpaces":true});
        // Reformat deliberately damaged spacing so a no-op is not a pass.
        let raw = if name.ends_with(".pm") {
            source.replace(" from ", "   from   ")
        } else {
            source.replace(" = ", "=")
        };
        assert_ne!(raw, source);
        assert_eq!(formatted(name, &raw, options.clone(), None), source);
        assert_eq!(formatted(name, source, options, None), source);
    }
}
