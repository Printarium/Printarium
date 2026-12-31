use super::*;

#[test]
fn signature_help_tracks_nested_calls_implicit_commas_and_named_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let help = |text| probe(dir.path(), "demo.pf", text, "signatureHelp");
    for (source, name, active) in [
        ("x = flat(size(30mm, §))", "size", 1),
        ("x = flat(size(30mm, 20mm), §", "flat", 1),
        ("x = draw.fill(area, color = rgb(§))", "rgb", 0),
        ("x = part(stock, checks = [§])", "part", 5),
        ("x = part(stock, checks = [], §)", "part", 1),
        ("x = part(stock\n  fr§ont = [])", "part", 1),
        ("x = part(stock // first\n  §)", "part", 1),
        ("x = paper.add(card, marks = §)", "paper.add", 3),
        ("x = spot(\"(,)\", §)", "spot", 1),
        ("x = form.fold([one, two], §", "form.fold", 1),
    ] {
        let result = help(source);
        let signature = &result["signatures"][0];
        assert!(
            signature["label"]
                .as_str()
                .is_some_and(|s| s.starts_with(&format!("{name}("))),
            "{source}: {result}"
        );
        assert_eq!(result["activeParameter"], active, "{source}: {result}");
        assert!(signature["parameters"][active]["label"].is_string());
    }
    assert!(help("x = flat(size(10mm, 20mm))§").is_null());
    assert!(help("x = flat( // ignored(§").is_null());
    assert!(help("x = unknown(§").is_null());
    assert!(help("f(§n: Int): Int = n").is_null());
    assert!(help("type Maybe[A] = none | some(§A)").is_null());
}

#[test]
fn named_arguments_are_ranked_once_and_skip_supplied_values() {
    let dir = tempfile::tempdir().unwrap();
    let complete = |text| probe(dir.path(), "demo.pf", text, "completion");
    let items = complete("emit [part(stock, fr§)]");
    assert_eq!(items[0]["label"], "front");
    assert_eq!(items[0]["insertText"], "front = ");
    assert_eq!(items[0]["detail"], "front: [Layer] = []");
    assert_eq!(items[0]["preselect"], true);
    let items = complete("x = part(stock, front = [], §, checks = [])");
    assert_eq!(labels(&items), ["reverse", "marks", "placed"]);
    let items = complete("x = paper.add(card, marks = [], §)");
    assert_eq!(labels(&items), ["front", "reverse", "checks"]);
    let items = complete("x = part(stock, fr§ont = [])");
    assert_eq!(items[0]["insertText"], "front");
    let items = complete("x = part(stock, front = §)");
    assert!(!labels(&items).contains(&"checks"));
    let items = complete("x = part(stock\n  §)");
    assert_eq!(items[0]["label"], "front");
}

#[test]
fn parameter_labels_resolve_to_the_declaration_not_an_outer_variable() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let module = root.join("helper.pf");
    std::fs::write(
        &module,
        "bump(width: Length, by: Length = 1mm): Length = width + by\n",
    )
    .unwrap();
    let query = |call: &str, method| {
        probe(
            root,
            "demo.pf",
            &format!("import helper as h\nwidth = 1mm\ny = h.bump({call})\nemit []"),
            method,
        )
    };
    let label = query("wi§dth = width", "definition");
    assert_eq!(label["uri"], uri(&module));
    assert_eq!(label["range"]["start"], json!({"line":0,"character":5}));
    let value = query("width = wi§dth", "definition");
    assert_eq!(value["range"]["start"], json!({"line":1,"character":0}));
    assert_eq!(
        query("width, b§y = 3mm", "hover")["contents"]["value"],
        "by: Length = 1mm"
    );
    assert_eq!(
        query("width, §", "signatureHelp")["signatures"][0]["label"],
        "h.bump(width: Length, by: Length = 1mm): Length"
    );
    let record = "type Cell[A](key: Text, value: A)\nx = Cell(\"a\", val§ue = 3mm)\nemit []";
    let result = probe(root, "demo.pf", record, "definition");
    assert_eq!(result["range"]["start"], json!({"line":0,"character":24}));
    let variant = "type Maybe[A] = none | some(A)\nx = some(§)\nemit []";
    assert_eq!(
        probe(root, "demo.pf", variant, "signatureHelp")["signatures"][0]["label"],
        "some(A): Maybe[A]"
    );
}

#[test]
fn snippets_use_required_parameter_names_only_when_requested() {
    let dir = tempfile::tempdir().unwrap();
    let doc = uri(&dir.path().join("demo.pf"));
    let suggest = |source: &str, col, name: &str, snippets| {
        let replies = session(&[
            json!({"id":0,"method":"initialize","params":{"capabilities":{"textDocument":{"completion":{"completionItem":{"snippetSupport":snippets}}}}}}),
            open(&doc, source),
            request(1, "completion", &doc, 0, col),
        ]);
        replies.last().unwrap()["result"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["label"] == name)
            .unwrap()
            .clone()
    };
    let fill = suggest("x = draw.", 9, "fill", true);
    assert_eq!(fill["insertTextFormat"], 2);
    assert_eq!(fill["insertText"], "fill(${1:region}, ${2:color})$0");
    assert_eq!(
        suggest("x = fla", 7, "flat", true)["insertText"],
        "flat(${1:size})$0"
    );
    assert_eq!(
        suggest("x = color.bla", 13, "black", true)["insertText"],
        "black()$0"
    );
    for result in [
        suggest("x = draw.", 9, "fill", false),
        suggest("x = draw.fill()", 13, "fill", true),
    ] {
        assert_ne!(result["insertTextFormat"], 2);
    }
}
