//! Import paths, defining names and explicitly chosen local names have
//! different editing behavior, even when they share a spelling.
use super::*;
use std::fs;

fn rename(root: &Path, marked: &str, name: &str) -> Value {
    let (before, after) = marked.split_once('§').unwrap();
    let doc = uri(&root.join("main.pf"));
    let line = before.matches('\n').count();
    let col = before.rsplit('\n').next().unwrap().encode_utf16().count();
    let mut query = request(1, "rename", &doc, line, col);
    query["params"]["newName"] = name.into();
    let responses = session(&[
        json!({"id":0,"method":"initialize","params":{"rootUri":uri(root)}}),
        open(&doc, &format!("{before}{after}")),
        query,
    ]);
    let response = responses.last().unwrap();
    let changes = &response["result"]["changes"];
    assert!(changes.is_object(), "{response}");
    changes.clone()
}

#[test]
fn imported_functions_follow_the_export_until_explicitly_aliased() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let main = uri(&root.join("main.pf"));
    let tools = uri(&root.join("tools.pf"));
    let client = uri(&root.join("client.pf"));
    fs::write(
        root.join("tools.pf"),
        "// Scale up.\nscale(n: Int): Int = n * 2",
    )
    .unwrap();
    fs::write(
        root.join("client.pf"),
        "from tools import scale\nanswer = scale(3)\nemit []",
    )
    .unwrap();
    let code = "from tools import scale as twice\nx = twice(n = 3)\nemit []";
    for needle in ["scale", "twice", "twice("] {
        let marked = code.replacen(needle, &format!("§{needle}"), 1);
        let def = probe(root, "main.pf", &marked, "definition");
        assert_eq!(def["uri"], tools, "{needle}: {def}");
        assert_eq!(def["range"]["start"], json!({"line":1,"character":0}));
    }
    let marked = code.replace("scale", "sc§ale");
    let refs = probe(root, "main.pf", &marked, "references");
    assert_eq!(refs.as_array().unwrap().len(), 4, "{refs}");
    let edits = rename(root, &marked, "enlarge");
    assert_eq!(edits[&tools].as_array().unwrap().len(), 1);
    assert_eq!(edits[&client].as_array().unwrap().len(), 2);
    assert_eq!(edits[&main].as_array().unwrap().len(), 1);
    assert_eq!(edits[&main][0]["range"]["start"]["character"], 18);
    let edits = rename(root, &code.replace("twice(", "tw§ice("), "doubleIt");
    assert_eq!(edits.as_object().unwrap().len(), 1);
    assert_eq!(edits[&main].as_array().unwrap().len(), 2);
    let edits = rename(root, &code.replace("n = 3", "§n = 3"), "factor");
    assert_eq!(edits[&tools].as_array().unwrap().len(), 2);
    assert_eq!(edits[&main].as_array().unwrap().len(), 1);

    let mut references = request(1, "references", &main, 1, 6);
    references["params"]["context"] = json!({"includeDeclaration":false});
    let results = session(&[
        json!({"id":0,"method":"initialize","params":{"rootUri":uri(root)}}),
        open(&main, code),
        references,
    ]);
    let uses = &results.last().unwrap()["result"];
    assert_eq!(uses.as_array().unwrap().len(), 1);
    assert_eq!(uses[0]["range"]["start"], json!({"line":1,"character":4}));
}

#[test]
fn module_rename_introduces_an_alias_without_editing_the_file_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let main = uri(&root.join("main.pf"));
    fs::create_dir(root.join("tools")).unwrap();
    let helper = root.join("tools/marks.pf");
    fs::write(&helper, "width(): Length = 2mm").unwrap();
    for line in [
        "import tools.marks",
        "from tools import marks",
        "from .tools import marks",
    ] {
        let marked = format!("{line}\nx = mar§ks.width()\nemit []");
        let def = probe(root, "main.pf", &marked, "definition");
        assert_eq!(def["uri"], uri(&helper), "{line}");
        let changes = rename(root, &marked, "rulers");
        assert_eq!(changes.as_object().unwrap().len(), 1);
        assert_eq!(changes[&main][0]["newText"], "marks as rulers");
        assert_eq!(changes[&main][1]["newText"], "rulers");
    }
    let marked = "import tools.marks as m\nx = m§.width()\nemit []";
    let changes = rename(root, marked, "rulers");
    assert_eq!(changes[&main][0]["newText"], "rulers");
    assert_eq!(changes[&main][0]["range"]["start"]["character"], 22);
}

#[test]
fn imported_types_choices_aliases_and_record_fields_have_distinct_sites() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let main = uri(&root.join("main.pf"));
    let dep = root.join("data.pf");
    fs::write(
        &dep,
        "type Cell(width: Int)\ntype Maybe = some(Cell) | none",
    )
    .unwrap();
    let code = "from data import (\n  Cell as Row, Maybe,\n  some as present, none,\n)\nread(x: Maybe): Int =\n  match x\n    present(r) => r.width\n    none => 0\na = present(Row(width = 2))\nemit []";
    for (needle, new, dep_hits, main_hits) in [
        ("Cell", "Boxed", 2, 1),
        ("Row(", "Item", 0, 2),
        ("Maybe):", "Optional", 1, 2),
        ("present(r)", "found", 0, 3),
        ("none =>", "empty", 1, 2),
        ("width =", "length", 1, 2),
    ] {
        let marked = code.replace(needle, &format!("§{needle}"));
        let changes = rename(root, &marked, new);
        assert_eq!(
            changes[&main].as_array().unwrap().len(),
            main_hits,
            "{needle}: {changes}"
        );
        assert_eq!(
            changes[uri(&dep)].as_array().map_or(0, Vec::len),
            dep_hits,
            "{needle}: {changes}"
        );
    }
    let def = probe(
        root,
        "main.pf",
        &code.replace("present(r)", "pres§ent(r)"),
        "definition",
    );
    assert_eq!(def["uri"], uri(&dep));
    assert_eq!(def["range"]["start"], json!({"line":1,"character":13}));
}

#[test]
fn grouped_import_bindings_have_their_own_outline_and_token_roles() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("data.pf"),
        "type Cell(width: Int)\ntype Value = idle | busy\nanswer(): Int = 42",
    )
    .unwrap();
    let source = "from .data import (\n  Cell as Row, Value,\n  idle, answer as get,\n)\nx = Row(get())\ny = idle\nemit []";
    let doc = uri(&root.join("main.pf"));
    let responses = session(&[
        json!({"id":0,"method":"initialize","params":{"rootUri":uri(root),"capabilities":{"textDocument":{"documentSymbol":{"hierarchicalDocumentSymbolSupport":true}}}}}),
        open(&doc, source),
        request(1, "documentSymbol", &doc, 0, 0),
        request(2, "semanticTokens/full", &doc, 0, 0),
    ]);
    let result = |id| &responses.iter().find(|item| item["id"] == id).unwrap()["result"];
    let symbols = result(1).as_array().unwrap();
    assert_eq!(
        symbols[..4]
            .iter()
            .map(|v| v["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Row", "Value", "idle", "get"]
    );
    assert_eq!(
        symbols[0]["selectionRange"]["start"],
        json!({"line":1,"character":10})
    );
    let legend = &result(0)["capabilities"]["semanticTokensProvider"]["legend"]["tokenTypes"];
    let tokens = result(2)["data"].as_array().unwrap().as_chunks::<5>().0;
    let kinds = tokens
        .iter()
        .map(|item| {
            (
                legend[item[3].as_u64().unwrap() as usize].as_str().unwrap(),
                item[4].as_u64().unwrap() & 1 != 0,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        [
            ("namespace", false),
            ("struct", false),
            ("struct", true),
            ("enum", true),
            ("enumMember", true),
            ("function", false),
            ("function", true),
            ("variable", true),
            ("struct", false),
            ("function", false),
            ("variable", true),
            ("enumMember", false),
        ]
    );
}

#[test]
fn formatting_preserves_relative_depth_grouping_and_comments() {
    let dir = tempfile::tempdir().unwrap();
    let raw = "from   ..  import   marks\nfrom  . tools . data import(\n Cell  as Row ,// 🌱\n   answer,\n)\nimport   a . b  ,  c as d\nemit []";
    let expected = "from .. import marks\nfrom .tools.data import (\n  Cell as Row, // 🌱\n  answer,\n)\nimport a.b, c as d\nemit []";
    let format = |text: &str| probe(dir.path(), "demo.pf", &format!("{text}§"), "formatting");
    let edits = format(raw);
    let edit = &edits[0];
    let index = |point: &Value| {
        let line = point["line"].as_u64().unwrap() as usize;
        raw.split_inclusive('\n')
            .take(line)
            .map(str::len)
            .sum::<usize>()
            + point["character"].as_u64().unwrap() as usize
    };
    let mut after = raw.to_owned();
    after.replace_range(
        index(&edit["range"]["start"])..index(&edit["range"]["end"]),
        edit["newText"].as_str().unwrap(),
    );
    assert_eq!(after, expected);
    assert_eq!(format(&after), json!([]));
}

#[test]
fn imported_rgb_is_not_an_ink_swatch() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("tools.pf"), "read(t: Text): Text = t").unwrap();
    let source = "from tools import read as rgb\nlabel = rgb(\"#FFFFFF\")\nemit []§";
    assert_eq!(
        probe(dir.path(), "main.pf", source, "documentColor"),
        json!([])
    );
}
