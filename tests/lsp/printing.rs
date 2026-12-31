use super::*;

#[test]
fn picker_edits_only_the_appearance_of_an_ink_and_respects_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let src = "\u{feff}inks = [spot(\"🧪 #FFFFFF\", \"#12659a\"), color.rgb(hex = \"#00AA55\"), rgb(\"#FFFFFF\")]\r\ncaption = \"#010203\" // rgb(\"#FFFFFF\")\r\nemit []";
    let colors = probe(dir.path(), "main.pf", &format!("{src}§"), "documentColor");
    assert_eq!(colors.as_array().unwrap().len(), 3);
    let start = src[3..src.find("#12659a").unwrap()].encode_utf16().count();
    let selection =
        json!({"start":{"line":0,"character":start},"end":{"line":0,"character":start+7}});
    assert_eq!(colors[0]["range"], selection);
    assert_eq!(colors[1]["color"]["green"], 170.0 / 255.0);
    let doc = uri(&dir.path().join("main.pf"));
    let present = |id, range: Value| json!({"id":id,"method":"textDocument/colorPresentation","params":{"textDocument":{"uri":doc},"color":{"red":0.5,"blue":1.0,"green":0.0,"alpha":1.0},"range":range}});
    let results = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&doc, src),
        present(1, selection.clone()),
        present(2, Value::Null),
    ]);
    assert_eq!(
        results[2]["result"][0]["textEdit"],
        json!({"range":selection,"newText":"#8000FF"})
    );
    assert_eq!(results[3]["result"], json!([]));
    assert_eq!(
        probe(
            dir.path(),
            "main.pf",
            "rgb(t: Text): Text = t\ns = rgb(\"#FFFFFF\")\nemit []§",
            "documentColor"
        ),
        json!([])
    );
    let ordered = probe(
        dir.path(),
        "main.pf",
        "c = spot(hex = \"#FF8800\", name = \"#000000\")\nemit []§",
        "documentColor",
    );
    assert_eq!(ordered.as_array().unwrap().len(), 1);
    assert_eq!(ordered[0]["color"]["red"], 1.);
}

#[test]
fn physical_units_and_inferred_types_have_precise_locations() {
    let dir = tempfile::tempdir().unwrap();
    for (file, source, text) in [
        ("a.pf", "x = 7§2pt\nemit []", "25.4 mm"),
        ("a.pf", "x = -9§0deg\nemit []", "-1.570796 rad"),
        ("a.pm", "export a from B.c\n  margin 25.§4mm", "72 pt"),
    ] {
        let hover = probe(dir.path(), file, source, "hover");
        assert!(
            hover["contents"]["value"]
                .as_str()
                .is_some_and(|v| v.contains(text)),
            "{hover}"
        );
    }
    let hints = probe(
        dir.path(),
        "a.pf",
        "input w: Length = 8mm\ns = size(w, 12mm)\nemit []§",
        "inlayHint",
    );
    assert_eq!(
        hints,
        json!([{"kind":1,"position":{"line":1,"character":1},"label":": Size"}])
    );
}

#[test]
fn mapping_suggestions_are_specific_to_the_selected_group_and_geometry() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("main.pf"),
        r##"page = flat(size(20mm, 30mm))
art = [fill(page.region, spot("Lake Blue", "#12659A"))]
emit cards = [instance("body", part(bifold(size(10mm, 15mm))))]
emit labels = [instance("tag", part(page, front = art, marks = [mask("foil", page.region)]))]"##,
    )
    .unwrap();
    let query = |group, tail, method| {
        probe(
            dir.path(),
            "Printarium.pm",
            &format!("entry Main \"main.pf\"\nexport e from Main.{group}\n  {tail}"),
            method,
        )
    };
    let list = |group, tail| query(group, tail, "completion");
    assert_eq!(labels(&list("cards", "part §")), ["body"]);
    assert_eq!(labels(&list("labels", "part §")), ["tag"]);
    assert_eq!(labels(&list("cards", "map §")), ["crease", "cut"]);
    assert_eq!(labels(&list("labels", "map §")), ["cut", "foil"]);
    let processes = list("cards", "map crease process §");
    assert_eq!(processes[0]["label"], "\"Structural.Creasing\"");
    assert!(!labels(&processes).contains(&"\"Varnish\""));
    assert!(labels(&list("labels", "map foil colorant §")).contains(&"\"Lake Blue\""));
    let layer = list("cards", "map crease layer \"Cre§\"");
    assert_eq!(layer[0]["textEdit"]["newText"], "\"Crease\"");
    assert_eq!(
        labels(&list("cards", "map cut spot \"§")),
        ["\"CutContour\""]
    );
    let hover = query("lab§els", "take art", "hover");
    let text = hover["contents"]["value"].as_str().unwrap();
    assert!(
        text.contains("Lake Blue") && text.contains("foil") && !text.contains("crease"),
        "{text}"
    );
}

#[test]
fn imported_function_notes_appear_in_all_three_providers() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("helper.pf"),
        "// Return the trim width.\n// Keep the original value.\ntrim(w: Length): Length = w\n",
    )
    .unwrap();
    for (method, line) in [
        ("hover", "h.tr§im(4mm)"),
        ("completion", "h.tr§"),
        ("signatureHelp", "h.trim(§)"),
    ] {
        let result = probe(
            dir.path(),
            "a.pf",
            &format!("import helper as h\nx = {line}\nemit []"),
            method,
        );
        let text = result.to_string();
        assert!(
            text.contains("Return the trim width.") && text.contains("h.trim(w)"),
            "{method}: {text}"
        );
    }
    let source = "from std.layout import align as box\nx = box.f§it()\nemit []";
    let value = probe(dir.path(), "main.pf", source, "hover");
    assert!(
        value["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("Scale uniformly")
    );
}

#[test]
fn search_sees_unopened_modules_and_prefers_dirty_buffers() {
    let dir = tempfile::tempdir().unwrap();
    let anonymous = probe(dir.path(), "book.pf", "emit []§", "documentSymbol");
    assert_eq!(anonymous[0]["name"], "book");
    // The editor and filesystem can spell the same filename differently.
    let path = dir.path().join("Cafe\u{301}.pf");
    let root = uri(dir.path());
    let doc = uri(&dir.path().join("Café.pf"));
    std::fs::write(path, "sizeOld(): Length = 2mm").unwrap();
    std::fs::write(dir.path().join("other.pf"), "sizeHelper(): Length = 5mm").unwrap();
    let response = session(&[
        json!({"id":0,"method":"initialize","params":{"rootUri":root,"capabilities":{"textDocument":{"documentSymbol":{"hierarchicalDocumentSymbolSupport":true}}}}}),
        open(
            &doc,
            "sizeNew(): Length = 3mm\nx = sizeNew()\nemit cards = []",
        ),
        json!({"id":1,"method":"workspace/symbol","params":{"query":"SIZE"}}),
        json!({"id":2,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":doc}}}),
    ]);
    let hits = &response[2]["result"];
    assert_eq!(hits.as_array().unwrap().len(), 2);
    assert_eq!(hits[0]["name"], "sizeNew");
    assert_eq!(hits[0]["location"]["uri"], doc);
    assert_eq!(hits[1]["name"], "sizeHelper");
    let symbols = &response[3]["result"];
    assert_eq!(symbols[2]["name"], "cards");
    assert_eq!(symbols[2]["selectionRange"]["start"]["character"], 5);
}
