use super::*;
use std::fs;

fn actions(root: &Path, path: &str, source: &str, kind: &str) -> (Vec<Value>, Vec<Value>) {
    let doc = uri(&root.join(path));
    let end = json!({"line":source.split('\n').count()-1,"character":source.rsplit('\n').next().unwrap().encode_utf16().count()});
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{"rootUri":uri(root)}}),
        open(&doc, source),
        json!({"id":1,"method":"textDocument/codeAction","params":{
            "textDocument":{"uri":doc},"range":{"start":{"line":0,"character":0},"end":end},
            "context":{"only":[kind],"diagnostics":[]}}}),
    ]);
    let problems = replies[1]["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .clone();
    let mut edits = vec![];
    for action in replies.last().unwrap()["result"].as_array().unwrap() {
        assert_eq!(action["kind"], kind);
        edits.extend(
            action["edit"]["changes"][&doc]
                .as_array()
                .unwrap()
                .iter()
                .cloned(),
        );
    }
    (problems, edits)
}

#[test]
fn auto_import_finds_public_siblings_parent_directories_and_bundled_modules() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("book")).unwrap();
    fs::write(root.join("tools.pf"), "margin(): Length = 2mm").unwrap();
    fs::write(
        root.join("book/spec.pf"),
        "type Label(w: Length)\n_private(): Int = 0",
    )
    .unwrap();
    fs::write(
        root.join("book/loop.pf"),
        "import main\nmargin(): Length = 3mm",
    )
    .unwrap();
    let run = |s| actions(root, "book/main.pf", s, "quickfix").1;
    let edits = run("\u{feff}w = margin()\r\nemit []");
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(edits[0]["newText"], "from ..tools import margin\r\n");
    // The editor hides the BOM. Position zero maps to the first byte after it.
    assert_eq!(edits[0]["range"]["start"]["character"], 0);
    let edits = run("read(label: Label): Length = label.w\nemit []");
    assert_eq!(edits[0]["newText"], "from spec import Label\n");
    let edits = run("import spec // leave this comment\npairs = saddle.order(4)\nemit []");
    assert_eq!(edits[0]["newText"], "import std.binding.saddle\n");
    assert_eq!(edits[0]["range"]["start"]["line"], 1);
    assert!(run("x = _private()\nemit []").is_empty());
}

#[test]
fn removing_an_unused_name_preserves_return_types_comments_aliases_and_newlines() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("helper.pf"),
        "type Count = One | Two\nvalue(): Count = One\nextra(): Int = 3",
    )
    .unwrap();
    let source = "// heading\r\nimport std.binding.saddle\r\nfrom helper import value as active, extra, Count\r\n// definitions\r\nf(): Count = active()\r\nemit []";
    let (hints, edits) = actions(root, "main.pf", source, "source.organizeImports");
    assert_eq!(hints.len(), 2, "{hints:?}");
    assert!(
        hints
            .iter()
            .all(|d| d["severity"] == 4 && d["tags"] == json!([1]))
    );
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[0]["newText"],
        "from helper import Count, value as active\r\n"
    );
    assert_eq!(edits[0]["range"]["start"]["line"], 1);
    assert_eq!(edits[0]["range"]["end"]["line"], 3);
    let (_, fixes) = actions(root, "main.pf", source, "quickfix");
    assert_eq!(fixes.len(), 2);
    assert_eq!(
        fixes[1]["newText"],
        "from helper import value as active, Count"
    );
    let clean = "from helper import Count, value as active\nf(): Count = active()\nemit []";
    assert_eq!(
        actions(root, "main.pf", clean, "source.organizeImports"),
        (vec![], vec![])
    );
    let commented = "from helper import (\n  value, // note\n  extra,\n)\nemit []";
    assert!(
        actions(root, "main.pf", commented, "source.organizeImports")
            .1
            .is_empty()
    );
}
