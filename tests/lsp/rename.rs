use super::*;

fn rename(root: &Path, file: &str, marked: &str, new_name: &str) -> Value {
    let (before, after) = marked.split_once('§').unwrap();
    let doc = uri(&root.join(file));
    let line = before.matches('\n').count();
    let col = before.rsplit('\n').next().unwrap().encode_utf16().count();
    let mut query = request(1, "rename", &doc, line, col);
    query["params"]["newName"] = new_name.into();
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{"rootUri":uri(root)}}),
        open(&doc, &format!("{before}{after}")),
        query,
    ]);
    replies.last().unwrap().clone()
}

fn edits<'a>(response: &'a Value, path: &Path) -> &'a [Value] {
    response["result"]["changes"][uri(path)]
        .as_array()
        .unwrap_or_else(|| panic!("{response}"))
}

#[test]
fn unopened_callers_and_unsaved_definitions_bind_to_one_module() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let dep = root.join("dep.pf");
    let main = root.join("card.pf");
    std::fs::write(&dep, "old(): Int = 0").unwrap();
    std::fs::write(root.join("other.pf"), "sizeOf(n: Int): Int = n").unwrap();
    std::fs::write(
        &main,
        "import dep as g, other as h\nx = g.sizeOf(1) + h.sizeOf(1)\nemit []",
    )
    .unwrap();
    let source = "size§Of(n: Int): Int = n\n// sizeOf\n";
    let refs = probe(root, "dep.pf", source, "references");
    assert_eq!(refs.as_array().unwrap().len(), 2, "{refs}");
    assert_eq!(
        probe(root, "dep.pf", source, "prepareRename")["placeholder"],
        "sizeOf"
    );
    let result = rename(root, "dep.pf", source, "measure");
    assert_eq!(edits(&result, &dep).len(), 1);
    assert_eq!(edits(&result, &main).len(), 1);
    assert_eq!(edits(&result, &main)[0]["newText"], "measure");
    assert_eq!(result["result"]["changes"].as_object().unwrap().len(), 2);
    assert_eq!(std::fs::read_to_string(dep).unwrap(), "old(): Int = 0");
}

#[test]
fn input_and_group_renames_follow_pm_bindings_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = root.join("card.pf");
    let pm = root.join("Printarium.pm");
    let pf = "input width: Length = 30mm\ncard = frame(size(width, width), [])\nemit card = [card]";
    let config = "entry card \"card.pf\"\n  width = 40mm\nexport card from card.card";
    std::fs::write(&file, pf).unwrap();
    std::fs::write(&pm, config).unwrap();
    let result = rename(
        root,
        "card.pf",
        &pf.replace("input width", "input w§idth"),
        "span",
    );
    assert_eq!(edits(&result, &file).len(), 3);
    assert_eq!(edits(&result, &pm).len(), 1);
    let result = rename(
        root,
        "Printarium.pm",
        &config.replace(".card", ".ca§rd"),
        "covers",
    );
    assert_eq!(edits(&result, &file).len(), 1);
    assert_eq!(
        edits(&result, &file)[0]["range"]["start"],
        json!({"line":2,"character":5})
    );
    assert_eq!(edits(&result, &pm).len(), 1);
    let result = rename(
        root,
        "Printarium.pm",
        &config.replace("from card", "from ca§rd"),
        "Folded Card",
    );
    assert_eq!(edits(&result, &pm).len(), 2);
    assert_eq!(edits(&result, &pm)[0]["newText"], "\"Folded Card\"");
    assert_eq!(result["result"]["changes"].as_object().unwrap().len(), 1);
    let uses = probe(
        root,
        "card.pf",
        &pf.replace("emit card", "emit ca§rd"),
        "references",
    );
    assert!(
        uses.as_array()
            .unwrap()
            .iter()
            .any(|item| item["uri"] == uri(&pm))
    );
}

#[test]
fn named_parameter_record_field_and_same_named_local_are_independent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let helper = root.join("helper.pf");
    let file = root.join("main.pf");
    let library = "type Row[A](width: A)\nbump(width: Length): Length = width + 1mm";
    std::fs::write(&helper, library).unwrap();
    let code = "import helper as m\nwidth = 2mm\nr = m.Row(width = width)\na = m.bump(width = r.width)\nemit []";
    std::fs::write(&file, code).unwrap();
    let field = code.replace("r.width", "r.w§idth");
    let def = probe(root, "main.pf", &field, "definition");
    assert_eq!(def["uri"], uri(&helper));
    assert_eq!(def["range"]["start"], json!({"line":0,"character":12}));
    let r = rename(root, "main.pf", &field, "breadth");
    assert_eq!(edits(&r, &helper).len(), 1);
    assert_eq!(edits(&r, &file).len(), 2);
    let r = rename(
        root,
        "main.pf",
        &code.replace("bump(width", "bump(wid§th"),
        "sizeX",
    );
    assert_eq!(edits(&r, &helper).len(), 2);
    assert_eq!(edits(&r, &file).len(), 1);
    let r = rename(
        root,
        "main.pf",
        &code.replace("width = 2", "w§idth = 2"),
        "widthMm",
    );
    assert_eq!(edits(&r, &file).len(), 2);
    assert_eq!(r["result"]["changes"].as_object().unwrap().len(), 1);
    let r = rename(
        root,
        "helper.pf",
        &library.replace("type Row", "type Ro§w"),
        "Box",
    );
    assert_eq!(edits(&r, &helper).len(), 1);
    assert_eq!(edits(&r, &file).len(), 1);
}

#[test]
fn renames_reject_conflicts_keywords_and_capture() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (text, new) in [
        ("a§ = 1\nb = 2\nemit []", "b"),
        ("a§ = 1\nemit []", "for"),
        ("a§ = 1\nemit []", "double width"),
        ("a§ = 1\nb = for i in 0..2\n  a + i\nemit []", "i"),
        ("type A§(n: Int)\ntype B(n: Int)", "B"),
        ("a§ = 1\nemit []", "w\nemit []"),
    ] {
        let result = rename(root, "demo.pf", text, new);
        assert_eq!(result["error"]["code"], -32803, "{text} → {new} {result}");
    }
    for text in [
        "x = po§int(1mm,1mm)\nemit []",
        "x = \"lab§el\"\nemit []",
        "// co§mment\nemit []",
    ] {
        assert!(probe(root, "demo.pf", text, "prepareRename").is_null());
    }
}

#[test]
fn generic_names_and_loop_variables_only_rename_their_own_scope() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let code = "type Cell[A](value: A)\nget[A](c: Cell[A]): A = c.value\nxs = for i in 0..4\n  i * 2\nys = for i in 0..4\n  i + 1\nemit []";
    for (from, into, new, count) in [
        ("get[A]", "get[§A]", "T", 3),
        ("type Cell[A]", "type Cell[A§]", "T", 2),
        ("i * 2", "i§ * 2", "index", 2),
    ] {
        let result = rename(root, "demo.pf", &code.replace(from, into), new);
        assert_eq!(
            edits(&result, &root.join("demo.pf")).len(),
            count,
            "{result}"
        );
    }
}

#[test]
fn match_arms_resolve_to_their_imported_choice() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let helper = root.join("helper.pf");
    let caller = root.join("caller.pf");
    let library = "type Maybe[A] = some(A) | none";
    let code = "import helper as h\nvalue(x: h.Maybe[Int]): Int =\n  match x\n    some(n) => n\n    none => 0\na = value(h.some(1))\nemit []";
    std::fs::write(&helper, library).unwrap();
    std::fs::write(&caller, code).unwrap();
    let marked = code.replace("some(n)", "so§me(n)");
    let def = probe(root, "caller.pf", &marked, "definition");
    assert_eq!(def["uri"], uri(&helper), "{def}");
    let result = rename(root, "caller.pf", &marked, "present");
    assert_eq!(edits(&result, &helper).len(), 1);
    assert_eq!(edits(&result, &caller).len(), 2);
    let result = rename(
        root,
        "helper.pf",
        "type May§be[A] = some(A) | none",
        "Option",
    );
    assert_eq!(edits(&result, &caller).len(), 1);
}

#[test]
fn broken_caller_cannot_silently_lose_a_field_reference() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let library = "type Row(wid§th: Length)\nrow(): Row = Row(1mm)";
    std::fs::write(root.join("helper.pf"), library.replace('§', "")).unwrap();
    let caller = root.join("caller.pf");
    for broken in [
        "import helper as h\nx = missing\ny = h.row().width\nemit []",
        "import helper as h\nx = h.row().width\nemit [",
    ] {
        std::fs::write(&caller, broken).unwrap();
        let result = rename(root, "helper.pf", library, "breadth");
        assert_eq!(result["error"]["code"], -32803, "{result}");
    }
    std::fs::write(&caller, "import other as h\nx = h.width(\n").unwrap();
    let result = rename(root, "helper.pf", library, "breadth");
    assert_eq!(edits(&result, &root.join("helper.pf")).len(), 1);
}
