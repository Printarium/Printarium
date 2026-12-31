//! Multiple diagnostics and quick fixes over stdio.
use super::*;

fn query(name: &str, source: &str) -> (Vec<Value>, Vec<Value>) {
    let dir = tempfile::tempdir().unwrap();
    let doc = uri(&dir.path().join(name));
    let range = json!({"start":{"line":0,"character":0},
        "end":{"line":source.split('\n').count()-1,"character":source.rsplit('\n').next().unwrap().encode_utf16().count()}});
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&doc, source),
        json!({"id":1,"method":"textDocument/codeAction","params":{"textDocument":{"uri":doc},
          "range":range,"context":{"only":["quickfix"],"diagnostics":[]}}}),
    ]);
    let diagnostics = replies[1]["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .clone();
    let edits = replies[2]["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|action| {
            assert_eq!(action["kind"], "quickfix");
            assert!(diagnostics.contains(&action["diagnostics"][0]));
            assert_eq!(action["edit"]["changes"].as_object().unwrap().len(), 1);
            let changes = action["edit"]["changes"][&doc].as_array().unwrap();
            assert_eq!(changes.len(), 1);
            changes[0].clone()
        })
        .collect();
    (diagnostics, edits)
}

#[test]
fn independent_errors_have_original_utf16_ranges_and_literal_fixes() {
    let src = "\u{feff}x = point(1deg, 2mm)\r\ny = point(1mm, 2deg)\r\nemit []";
    let (d, e) = query("sheet.pf", src);
    assert_eq!(d.len(), 2, "{d:?}");
    assert_eq!(d[0]["message"], "expected Length, found Angle");
    assert_eq!(d[0]["range"]["start"], json!({"line":0,"character":10}));
    assert_eq!(d[1]["range"]["start"], json!({"line":1,"character":15}));
    assert_eq!(
        e.iter()
            .map(|edit| edit["newText"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["1mm", "1pt", "2mm", "2pt"]
    );
    assert_eq!(e[2]["range"], d[1]["range"]);
    let (d, e) = query("sheet.pf", "angle = 3deg\nx = point(angle, 1mm)\nemit []");
    assert_eq!(d.len(), 1);
    assert!(e.is_empty());
    let (d, e) = query(
        "sheet.pf",
        "input turn: Angle = 3e1mm\ninput w: Length = 10deg\nemit []",
    );
    assert_eq!(d.len(), 2);
    assert_eq!(e[0]["newText"], "3e1deg");
}

#[test]
fn skip_cascades_and_never_leak_an_unfinished_loop_scope() {
    let (d, _) = query(
        "sheet.pf",
        "a = for i in 0..3\n  unmapped\nb = a\nc = i\nd = 1mm + 4deg\nemit [b]",
    );
    assert_eq!(
        d.iter()
            .map(|item| item["message"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "undefined value unmapped",
            "undefined value i",
            "invalid operand types: Length + Angle"
        ]
    );
    let src = (0..40)
        .map(|i| format!("v{i} = unknown{i}\n"))
        .collect::<String>()
        + "emit []";
    assert_eq!(query("sheet.pf", &src).0.len(), 16);
    let (d, _) = query("sheet.pf", "x = 2cm\ny = 30um\nemit []");
    assert_eq!(d.len(), 2);
    assert_eq!(d[1]["range"]["start"]["line"], 1);
}

#[test]
fn quick_fixes_find_the_offending_identifier_not_nearby_values() {
    for (src, old, new) in [
        ("x = piont(1mm,2mm)\nemit []", "piont", "point"),
        ("x = draw.fil([], color.black())\nemit []", "fil", "fill"),
        ("input w: Lenght = 1mm\nemit []", "Lenght", "Length"),
        (
            "emit [part(flat(size(1mm,2mm)), frnot = [])]",
            "frnot",
            "front",
        ),
        ("x = point(1mm, 2mm).xx\nemit []", "xx", "x"),
        ("width = 1mm\nx = widht\nemit []", "widht", "width"),
    ] {
        let (d, e) = query("sheet.pf", src);
        assert_eq!(e.len(), 1, "{src}: {d:?} {e:?}");
        assert_eq!(e[0]["newText"], new, "{src}");
        let start = &e[0]["range"]["start"];
        let row = src
            .lines()
            .nth(start["line"].as_u64().unwrap() as usize)
            .unwrap();
        assert_eq!(start["character"], row.find(old).unwrap(), "{src}");
        assert!(
            query("sheet.pf", &src.replace(old, new)).0.is_empty(),
            "{src}"
        );
    }
    // Both locals are one character away.
    assert!(
        query("sheet.pf", "rows = 1\nrose = 2\nx = rowe\nemit []")
            .1
            .is_empty()
    );
}

#[test]
fn close_missing_delimiters_before_comments_without_touching_artwork() {
    let (d, e) = query("a.pf", "emit [frame(size(1mm,2mm), [] // trim");
    assert_eq!(e.len(), 1, "{d:?}");
    assert_eq!(e[0]["newText"], ")]");
    assert_eq!(e[0]["range"]["start"]["character"], 29);
    let (d, e) = query("a.pf", "title = \"🌲hello\r\nemit []");
    assert_eq!(e.len(), 1, "{d:?}");
    assert_eq!(e[0]["newText"], "\"");
    assert_eq!(e[0]["range"]["start"]["character"], 16);
}

#[test]
fn pm_options_recover_line_by_line_and_preserve_key_names() {
    let src = "entry Card \"card.pf\"\nexport proofs from Card.front\n  formt pdf\n  files groupp\n  bleed 5deg";
    let (d, e) = query("Printarium.pm", src);
    assert_eq!(d.len(), 3, "{d:?}");
    assert_eq!(
        e.iter()
            .map(|v| v["newText"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["format", "group", "5mm", "5pt"],
        "{e:?}"
    );
    assert_eq!(e[2]["range"]["start"]["line"], 4);
    assert!(
        query("Printarium.pm", "entry Card \"missing.pf\"")
            .1
            .is_empty()
    );
}

#[test]
fn code_actions_reject_out_of_range_filtered_or_stale_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let doc = uri(&dir.path().join("sheet.pf"));
    let mut requests = vec![
        json!({"id":0,"method":"initialize","params":{}}),
        open(&doc, "x = point(1deg, 2mm)\nemit []"),
    ];
    for (id, line, kind, diagnostics) in [
        (1, 1, "quickfix", json!([])),
        (2, 0, "refactor", json!([])),
        (
            3,
            0,
            "quickfix",
            json!([{"source":"prtm","message":"stale"}]),
        ),
        (4, 0, "quickfix", json!([])),
    ] {
        let position = json!({"line":line,"character":11});
        requests.push(json!({"id":id,"method":"textDocument/codeAction","params":{"textDocument":{"uri":doc},
             "range":{"start":position,"end":position},"context":{"only":[kind],"diagnostics":diagnostics}}}));
    }
    for item in session(&requests).iter().skip(2) {
        assert_eq!(
            item["result"].as_array().unwrap().len(),
            if item["id"] == 4 { 2 } else { 0 }
        );
    }
}

#[test]
fn named_argument_can_be_fixed_from_its_label() {
    let dir = tempfile::tempdir().unwrap();
    let doc = uri(&dir.path().join("sheet.pf"));
    let source = "emit [part(flat(size(1mm,2mm)), frnot = [])]";
    let pos = json!({"line":0,"character":source.find("frnot").unwrap()+1});
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&doc, source),
        json!({"id":1,"method":"textDocument/codeAction","params":{"textDocument":{"uri":doc},
             "range":{"start":pos,"end":pos},"context":{"diagnostics":[]}}}),
    ]);
    assert_eq!(
        replies[2]["result"][0]["edit"]["changes"][&doc][0]["newText"],
        "front"
    );
}
