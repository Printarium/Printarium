use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use url::Url;

mod calls;
mod fixes;
mod format;
mod import_actions;
mod import_completion;
mod import_symbols;
mod marks;
mod printing;
mod rename;
mod semantic;

fn uri(path: &Path) -> String {
    Url::from_file_path(path).unwrap().to_string()
}

fn session(messages: &[Value]) -> Vec<Value> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_prtm"));
    command.arg("lsp");
    let mut server = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = server.stdin.take().unwrap();
    let mut frames = Vec::new();
    for msg in messages.iter().chain([
        &json!({"id":"end","method":"shutdown"}),
        &json!({"method":"exit"}),
    ]) {
        let mut msg = msg.clone();
        msg["jsonrpc"] = "2.0".into();
        let bytes = serde_json::to_vec(&msg).unwrap();
        write!(
            frames,
            "Content-Type: application/vscode-jsonrpc; charset=utf-8\r\nContent-Length: {}\r\n\r\n",
            bytes.len()
        )
        .unwrap();
        frames.extend(bytes);
    }
    let writer = std::thread::spawn(move || stdin.write_all(&frames));
    let result = server.wait_with_output().unwrap();
    writer.join().unwrap().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut remaining = String::from_utf8(result.stdout).unwrap();
    let mut replies = vec![];
    while !remaining.is_empty() {
        let (header, body) = remaining.split_once("\r\n\r\n").unwrap();
        let size: usize = header
            .strip_prefix("Content-Length: ")
            .unwrap()
            .parse()
            .unwrap();
        let (message, rest) = body.split_at(size);
        let msg: Value = serde_json::from_str(message).unwrap();
        assert_eq!(msg["jsonrpc"], "2.0");
        replies.push(msg);
        remaining = rest.to_owned();
    }
    assert_eq!(
        replies.pop().unwrap(),
        json!({"jsonrpc":"2.0","id":"end","result":null})
    );
    replies
}

fn open(uri: &str, text: &str) -> Value {
    json!({"method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":1,"languageId":"pf","text":text}}})
}

fn request(id: i32, method: &str, uri: &str, line: usize, column: usize) -> Value {
    json!({"id":id,"method":format!("textDocument/{method}"),"params":{"textDocument":{"uri":uri},"position":{"line":line,"character":column}}})
}

#[test]
fn stdio_utf16_diagnostics_incremental_edit_and_close() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Café carton.pf");
    let doc = uri(&path);
    let before = "name = \"🌲♣\"";
    let bad = format!("{before} @\r\nemit []");
    let at = before.encode_utf16().count();
    let response = session(&[
        request(0, "hover", &doc, 0, 0),
        json!({"id":1,"method":"initialize","params":{}}),
        json!({"method":"initialized","params":{}}),
        open(&doc, &bad),
        json!({"method":"textDocument/didChange","params":{
           "textDocument":{"uri":doc,"version":2},
           "contentChanges":[{"range":{"start":{"line":0,"character":at},"end":{"line":0,"character":at+2}},"text":""}]
        }}),
        request(2, "hover", &doc, 0, at - 3),
        json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":doc}}}),
        request(3, "unsupported", &doc, 0, 0),
    ]);
    assert_eq!(response[0]["error"]["code"], -32002);
    assert_eq!(
        response[0]["error"]["message"],
        "language server not initialized"
    );
    assert_eq!(
        response[1]["result"]["capabilities"]["positionEncoding"],
        "utf-16"
    );
    assert_eq!(response[2]["method"], "textDocument/publishDiagnostics");
    let params = &response[2]["params"];
    assert_eq!(params["uri"], doc);
    assert_eq!(params["version"], 1);
    assert_eq!(params["diagnostics"][0]["source"], "prtm");
    assert_eq!(params["diagnostics"][0]["message"], "invalid character");
    assert_eq!(
        params["diagnostics"][0]["range"]["start"],
        json!({"line":0,"character":at+1})
    );
    assert_eq!(response[3]["params"]["version"], 2);
    assert_eq!(response[3]["params"]["diagnostics"], json!([]));
    assert_eq!(response[4]["result"], Value::Null);
    assert_eq!(response[5]["params"]["diagnostics"], json!([]));
    assert_eq!(response[6]["error"]["code"], -32601);
    assert_eq!(response[6]["error"]["message"], "method not found");
    assert!(!path.exists());
}

#[test]
fn language_is_a_local_name_not_a_keyword_completion() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = uri(&tmp.path().join("local.pf"));
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&doc, ""),
        request(1, "completion", &doc, 0, 0),
        json!({"method":"textDocument/didChange","params":{
            "textDocument":{"uri":doc,"version":2},
            "contentChanges":[{"text":"language = \"ja\"\nx = language\nemit []"}]
        }}),
        request(2, "definition", &doc, 1, 9),
    ]);
    assert_eq!(replies[1]["params"]["diagnostics"], json!([]));
    let words = replies[2]["result"].as_array().unwrap();
    assert!(words.iter().any(|item| item["label"] == "import"));
    assert!(words.iter().any(|item| item["label"] == "from"));
    assert!(words.iter().all(|item| item["label"] != "use"));
    assert!(words.iter().all(|item| item["label"] != "language"));
    assert_eq!(replies[3]["params"]["diagnostics"], json!([]));
    assert_eq!(
        replies[4]["result"]["range"]["start"],
        json!({"line":0,"character":0})
    );
}

#[test]
fn unsaved_import_tracks_callers_and_editor_features() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("client");
    std::fs::create_dir(&folder).unwrap();
    let root = uri(tmp.path());
    let dep = uri(&tmp.path().join("shapes.pf"));
    let main = uri(&folder.join("entry.pf"));
    let src = "from .. import shapes as g\n// Standard modules are in scope.\nx = g.size()\ny = math.real(x)\nemit []";
    let module = "size(): Int = 42\n_private(): Int = 0";
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{"workspaceFolders":[{"uri":root,"name":"PF"}]}}),
        open(&dep, module),
        open(&main, src),
        request(1, "hover", &main, 3, 10),
        request(2, "definition", &main, 2, 6),
        request(3, "definition", &main, 3, 14),
        request(4, "completion", &main, 2, 6),
        request(5, "completion", &main, 3, 9),
        json!({"method":"textDocument/didChange","params":{
           "textDocument":{"uri":dep,"version":2},
           "contentChanges":[{"text":module.replace("size()","other()")}]
        }}),
        json!({"method":"textDocument/didChange","params":{
           "textDocument":{"uri":dep,"version":3},
           "contentChanges":[{"text":module}]
        }}),
        json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":dep}}}),
    ]);
    let result = |id| &replies.iter().find(|r| r["id"] == id).unwrap()["result"];
    assert!(
        result(1)["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("math.real(n: Int): Real")
    );
    assert_eq!(result(2)["uri"], dep);
    assert_eq!(result(2)["range"]["start"], json!({"line":0,"character":0}));
    assert_eq!(result(3)["uri"], main);
    assert_eq!(result(3)["range"]["start"], json!({"line":2,"character":0}));
    let names = |id| {
        result(id)
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["label"].as_str().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(4), ["size"]);
    assert!(names(5).contains(&"sin"));
    let diagnostics: Vec<_> = replies
        .iter()
        .filter(|r| r["params"]["uri"] == main)
        .map(|r| r["params"]["diagnostics"].as_array().unwrap().len())
        .collect();
    assert_eq!(diagnostics, [0, 1, 0, 1]);
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0);
}

#[test]
fn editor_exposes_part_signatures_and_requires_a_blank() {
    let tmp = tempfile::tempdir().unwrap();
    let main = uri(&tmp.path().join("material.pf"));
    let source = r#"
b = form.fold([])
c = fit.gap(0, 1, 1mm)
coat = finish.varnish(b.region)
emit [part(b, marks = [coat], checks = [c])]"#;
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&main, source),
        request(1, "completion", &main, 1, 9),
        request(2, "hover", &main, 2, 9),
        request(3, "hover", &main, 4, 7),
        request(4, "hover", &main, 3, 15),
        request(5, "completion", &main, 4, 6),
        json!({"method":"textDocument/didChange","params":{
           "textDocument":{"uri":main,"version":2},
           "contentChanges":[{"text":source.replace("part(b", "part([]")}]
        }}),
    ]);
    assert_eq!(replies[1]["params"]["diagnostics"], json!([]));
    let names = replies[2]["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["label"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        ["cylinder", "develop", "fold", "place", "point", "pose"]
    );
    let detail = |i: usize| {
        replies[i]["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .lines()
            .next()
            .unwrap()
    };
    assert_eq!(
        detail(3),
        "fit.gap(inner: Int, outer: Int, clearance: Length): Check"
    );
    assert_eq!(
        detail(4),
        "part(blank: Blank, front: [Layer] = [], reverse: [Layer] = [], marks: [Step] = [], placed: [Placement] = [], checks: [Check] = []): Part"
    );
    assert_eq!(
        detail(5),
        "finish.varnish(area: Region, side: Side = side.front(), id: Text?): Step"
    );
    let globals = labels(&replies[6]["result"]);
    for name in ["part", "instance"] {
        assert!(globals.contains(&name), "{globals:?}");
    }
    for name in ["black", "fragment", "document", "str"] {
        assert!(!globals.contains(&name), "{globals:?}");
    }
    let d = &replies[7]["params"]["diagnostics"][0];
    assert_eq!(d["range"]["start"]["line"], 4);
    assert!(d["message"].as_str().unwrap().contains("Blank"));
}

#[test]
fn emits_fields_and_bundled_imports_have_distinct_editor_targets() {
    let tmp = tempfile::tempdir().unwrap();
    let main = uri(&tmp.path().join("book.pf"));
    let source = r#"from std.imposition import grid
body = art.pages("book.pdf")
trim = body[0].trim
blank = paper.flat(body[0].size)
stock = part(blank).thickness
emit body = reverse(body[1..])
emit sheets = [grid.place(body, 2, (1mm, 1mm))]"#;
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&main, source),
        request(1, "hover", &main, 5, 6),
        request(2, "definition", &main, 5, 6),
        request(3, "references", &main, 1, 2),
        request(4, "definition", &main, 5, 22),
        request(5, "hover", &main, 2, 17),
        request(6, "completion", &main, 2, 15),
        request(7, "completion", &main, 4, 20),
        request(8, "hover", &main, 6, 22),
        request(9, "completion", &main, 0, 27),
        json!({"method":"textDocument/didChange","params":{
            "textDocument":{"uri":main,"version":2},
            "contentChanges":[{"text":"b = paper.flat((2mm, 5mm))\ns = b."}]
        }}),
        request(10, "completion", &main, 1, 6),
        json!({"method":"textDocument/didChange","params":{
            "textDocument":{"uri":main,"version":3},
            "contentChanges":[{"text":"import std.layout."}]
        }}),
        request(11, "completion", &main, 0, 18),
    ]);
    let result = |id| &replies.iter().find(|r| r["id"] == id).unwrap()["result"];
    let names = |id| {
        result(id)
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["label"].as_str().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(replies[1]["params"]["diagnostics"], json!([]));
    assert_eq!(result(1)["contents"]["value"], "output group body");
    assert_eq!(
        result(2)["range"]["start"],
        json!({"line":5, "character":5})
    );
    assert_eq!(result(3).as_array().unwrap().len(), 5);
    assert_eq!(
        result(4)["range"]["start"],
        json!({"line":1, "character":0})
    );
    assert_eq!(
        result(5)["contents"]["value"],
        "Graphic.trim: (Point, Point)"
    );
    assert!(names(6).contains(&"bleed"));
    assert!(!names(6).contains(&"thickness"));
    assert_eq!(names(7), ["height", "size", "thickness", "width"]);
    assert!(
        result(8)["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("place(")
    );
    assert_eq!(names(9), ["duplex", "grid"]);
    assert_eq!(result(9)[0]["textEdit"]["range"]["start"]["character"], 27);
    assert_eq!(result(9)[0]["textEdit"]["range"]["end"]["character"], 31);
    assert_eq!(
        names(10),
        ["height", "region", "size", "thickness", "width"]
    );
    assert_eq!(names(11), ["align", "pose"]);
    assert_eq!(result(11)[0]["textEdit"]["newText"], "align");
}

#[test]
fn workspace_roots_match_each_document() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("project");
    let inner = project.join("inner");
    let loose = tmp.path().join("loose");
    std::fs::create_dir_all(inner.join("cards")).unwrap();
    std::fs::create_dir(&loose).unwrap();
    let module = "size(): Int = 42";
    for dir in [&project, &inner, &loose] {
        std::fs::write(dir.join("size.pf"), module).unwrap();
    }
    let init = json!({"id":0,"method":"initialize","params":{"workspaceFolders":[
        {"uri":uri(&project),"name":"Project"}, {"uri":uri(&inner),"name":"Inner"}
    ]}});
    let main = uri(&inner.join("cards/main.pf"));
    let standalone = uri(&loose.join("card.pf"));
    let source = "import size as g\nx = g.size()\nemit []";
    let via_parent = format!("from .. {source}");
    let replies = session(&[
        init,
        open(&main, &via_parent),
        open(&uri(&inner.join("escape.pf")), &via_parent),
        open(&standalone, source),
        request(1, "definition", &standalone, 1, 6),
    ]);
    assert_eq!(replies[1]["params"]["diagnostics"], json!([]));
    assert!(
        replies[2]["params"]["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("escapes the project root")
    );
    assert_eq!(replies[3]["params"]["diagnostics"], json!([]));
    assert_eq!(replies[4]["result"]["uri"], uri(&loose.join("size.pf")));
}

#[test]
fn incomplete_completion_respects_workspace_roots() {
    let tmp = tempfile::tempdir().unwrap();
    let child = tmp.path().join("sub");
    std::fs::create_dir(&child).unwrap();
    std::fs::write(tmp.path().join("sizes.pf"), "width(): Length = 2mm").unwrap();
    let main = uri(&child.join("box.pf"));
    let with_root = |root: &Path| {
        session(&[
            json!({"id":0,"method":"initialize","params":{"rootUri":uri(root)}}),
            open(&main, "from .. import sizes as s\nw = s."),
            request(1, "completion", &main, 1, 6),
        ])
    };
    assert_eq!(
        with_root(tmp.path()).last().unwrap()["result"][0]["label"],
        "width"
    );
    assert_eq!(with_root(&child).last().unwrap()["result"], json!([]));
    assert_eq!(std::fs::read_dir(child).unwrap().count(), 0);
}

#[test]
fn nfd_entry_uses_editor_uri_until_closed_then_disk_spelling() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("art e\u{301}.pf");
    let disk = uri(&path);
    let editor = disk.replace("%CC%81", "%cc%81");
    let main = uri(&tmp.path().join("Printarium.pm"));
    let entry = "input count: Int = 42\nemit [frame(size(4mm, 2mm), [])]";
    std::fs::write(&path, entry).unwrap();
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&editor, "@"),
        open(&main, "entry Card \"art é.pf\"\n  count = 3"),
        json!({"method":"textDocument/didChange","params":{
            "textDocument":{"uri":editor,"version":2},
            "contentChanges":[{"text":format!("// Unsaved\n{entry}")}]
        }}),
        request(1, "definition", &main, 1, 6),
        json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":editor}}}),
        request(2, "definition", &main, 1, 6),
    ]);
    let bad = &replies[1]["params"];
    assert_eq!(bad["uri"], editor);
    assert_eq!(bad["version"], 1);
    assert_eq!(bad["diagnostics"].as_array().unwrap().len(), 1);
    let result = |id| &replies.iter().find(|r| r["id"] == id).unwrap()["result"];
    assert_eq!(result(1)["uri"], editor);
    assert_eq!(result(1)["range"]["start"]["line"], 1);
    assert_eq!(result(2)["uri"], disk);
    assert_eq!(result(2)["range"]["start"]["line"], 0);
}

#[test]
fn loops_and_inputs_respect_scope_across_initializers() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = uri(&tmp.path().join("grid.pf"));
    let source = "input count: Int = 4\ndots = for i in 0..count\n    x = i * 1mm\n    draw.fill(paper.disk((x, 1mm), 1mm), color.black())\n\nemit [part(paper.flat((20mm, 20mm)), front = dots)]";
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&doc, source),
        request(1, "definition", &doc, 1, 22),
        request(2, "definition", &doc, 2, 8),
        request(3, "references", &doc, 2, 8),
        request(4, "completion", &doc, 5, 0),
    ]);
    assert_eq!(replies[1]["params"]["diagnostics"], json!([]));
    assert_eq!(
        replies[2]["result"]["range"]["start"],
        json!({"line":0,"character":6})
    );
    assert_eq!(
        replies[3]["result"]["range"]["start"],
        json!({"line":1,"character":11})
    );
    assert_eq!(replies[4]["result"].as_array().unwrap().len(), 2);
    let labels: Vec<_> = replies[5]["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["label"].as_str().unwrap())
        .collect();
    for name in ["dots", "input", "for", "in", "count", "draw"] {
        assert!(labels.contains(&name), "{name}");
    }
    for name in ["i", "x", "ink", "std"] {
        assert!(!labels.contains(&name), "{name}");
    }
}

#[test]
fn records_variants_and_fold_state_share_the_checker_scope() {
    let tmp = tempfile::tempdir().unwrap();
    let main = uri(&tmp.path().join("layout.pf"));
    let source = r#"type Row[A](item: A)
type Maybe[A] = none | some(A)
rows = [some(Row(3mm)),none]
width = fold s = 1mm for row in rows
  match row
    some(r) => s + r.item
    none => s
emit sheets = [art.frame((width, 2mm), [])]"#;
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&main, source),
        request(1, "definition", &main, 5, 15),
        request(2, "definition", &main, 5, 19),
        request(3, "hover", &main, 5, 22),
        request(4, "completion", &main, 7, 0),
    ]);
    assert_eq!(replies[1]["params"]["diagnostics"], json!([]));
    assert_eq!(
        replies[2]["result"]["range"]["start"],
        json!({"line":3,"character":13})
    );
    assert_eq!(
        replies[3]["result"]["range"]["start"],
        json!({"line":5,"character":9})
    );
    assert_eq!(
        replies[4]["result"]["contents"]["value"],
        "Row[Length].item: Length"
    );
    let words = replies[5]["result"].as_array().unwrap();
    assert!(
        words
            .iter()
            .all(|w| !matches!(w["label"].as_str(), Some("row" | "r" | "s")))
    );
}

#[test]
fn pm_uses_unsaved_pf_inputs_and_the_field_registry() {
    let tmp = tempfile::tempdir().unwrap();
    let pm = uri(&tmp.path().join("Printarium.pm"));
    let pf = uri(&tmp.path().join("grid.pf"));
    let grid = "input rows: Int = 3\nemit grid = [part(flat(size(10mm, rows * 5mm)))]";
    let project = "entry Grid \"grid.pf\"\n  rows = 4\nexport a from Grid.grid\n  bleed 3mm";
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&pf, grid),
        open(&pm, project),
        request(1, "definition", &pm, 1, 4),
        request(2, "definition", &pm, 2, 16),
        request(3, "completion", &pm, 3, 3),
        request(4, "hover", &pm, 3, 4),
        request(5, "references", &pm, 2, 16),
        json!({"method":"textDocument/didChange","params":{
            "textDocument":{"uri":pf,"version":2},
            "contentChanges":[{"text":grid.replace("rows","cols")}]
        }}),
        json!({"method":"textDocument/didChange","params":{
            "textDocument":{"uri":pm,"version":2},
            "contentChanges":[{"text":project.replace("bleed","bled")}]
        }}),
    ]);
    let result = |id| &replies.iter().find(|r| r["id"] == id).unwrap()["result"];
    assert_eq!(result(1)["uri"], pf);
    assert_eq!(result(2)["uri"], pm);
    assert_eq!(result(2)["range"]["start"]["line"], 0);
    let fields = result(3).as_array().unwrap();
    assert!(fields.iter().any(|x| x["label"] == "bleed"));
    assert!(fields.iter().all(|x| x["label"] != "min_bleed"));
    assert!(
        result(4)["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("length")
    );
    assert_eq!(result(5).as_array().unwrap().len(), 2);
    let reports: Vec<_> = replies
        .iter()
        .filter(|r| r["params"]["uri"] == pm)
        .map(|r| &r["params"]["diagnostics"])
        .collect();
    assert_eq!(reports[0], &json!([]));
    assert!(reports[1][0]["message"].as_str().unwrap().contains("rows"));
    assert_eq!(reports[2][0]["range"]["start"]["line"], 3);
    assert!(std::fs::read_dir(tmp.path()).unwrap().next().is_none());
}

#[test]
fn pm_completes_export_fields_and_values() {
    let tmp = tempfile::tempdir().unwrap();
    let pm = uri(&tmp.path().join("press.pm"));
    let project = "entry Grid \"grid.pf\"\nexport art from Grid.sheet\n  take art\n  format pdf\n  files item\n  map cut layer \"Cut\"";
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&pm, project),
        request(1, "completion", &pm, 2, 7),
        request(2, "completion", &pm, 3, 9),
        request(3, "completion", &pm, 4, 8),
        request(4, "completion", &pm, 5, 10),
    ]);
    for (id, label) in [(1, "frames"), (2, "x4"), (3, "group"), (4, "spot")] {
        let r = replies.iter().find(|r| r["id"] == id).unwrap();
        assert!(
            r["result"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["label"] == label),
            "{r}"
        );
    }
}

#[test]
fn pm_checks_group_references_against_unsaved_entry_and_offers_implicit_name() {
    let temp = tempfile::tempdir().unwrap();
    let pm = uri(&temp.path().join("edition.pm"));
    let pf = uri(&temp.path().join("fold.pf"));
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&pf, "emit [part(flat(size(10mm, 5mm)))]"),
        open(&pm, "entry Card \"fold.pf\"\nexport art from Card.typo"),
        request(1, "completion", &pm, 1, 21),
    ]);
    let report = replies.iter().find(|r| r["params"]["uri"] == pm).unwrap();
    let d = &report["params"]["diagnostics"][0];
    assert!(
        d["message"]
            .as_str()
            .unwrap()
            .contains("unknown group typo"),
        "{report}"
    );
    assert_eq!(d["range"]["start"]["line"], 1);
    let items = replies.iter().find(|r| r["id"] == 1).unwrap()["result"]
        .as_array()
        .unwrap();
    assert!(items.iter().any(|x| x["label"] == "fold"), "{items:?}");
}

#[test]
fn incomplete_pm_entry_does_not_interrupt_completion() {
    let tmp = tempfile::tempdir().unwrap();
    let pm = uri(&tmp.path().join("early.pm"));
    let response = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&pm, "entry "),
        request(1, "completion", &pm, 0, 6),
        request(2, "completion", &pm, 0, 0),
    ]);
    assert!(
        response
            .iter()
            .any(|r| r["id"] == 2 && r["result"].is_array())
    );
}

// Exercise the editor at the cursor, before accepting a suggestion or typing
// the remainder of a declaration. The real buffer must stay untouched.
fn probe(root: &Path, file: &str, marked: &str, method: &str) -> Value {
    let (before, after) = marked.split_once('§').unwrap();
    let doc = uri(&root.join(file));
    let line = before.matches('\n').count();
    let col = before.rsplit('\n').next().unwrap().encode_utf16().count();
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{"rootUri":uri(root)}}),
        open(&doc, &format!("{before}{after}")),
        request(1, method, &doc, line, col),
    ]);
    let response = replies.last().unwrap();
    assert_eq!(response["id"], 1);
    assert!(response.get("error").is_none(), "{response}");
    response["result"].clone()
}

fn labels(result: &Value) -> Vec<&str> {
    result
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["label"].as_str().unwrap())
        .collect()
}

#[test]
fn suggestions_follow_the_cursor_through_unfinished_code() {
    let dir = tempfile::tempdir().unwrap();
    let complete = |s| probe(dir.path(), "main.pf", s, "completion");
    for source in ["input w: §", "input w: Le§ngth = 2mm\nemit []"] {
        let results = complete(source);
        assert_eq!(
            labels(&results),
            ["Angle", "Bool", "Int", "Length", "Real", "Text"]
        );
    }
    let result = complete("type Box(w: Length)\nget[A](xs: [§");
    for name in ["Length", "Graphic", "Box", "A"] {
        assert!(labels(&result).contains(&name), "{name} missing");
    }
    assert!(!labels(&result).contains(&"emit"));
    for (source, name) in [
        ("x = fla§", "flat"),
        ("x = §", "bifold"),
        ("dots = for i in 0..2\n  §", "i"),
        ("dots = for i in 0..2\n  point(i§", "i"),
        ("offset(dx: Length): Length =\n  min(d§", "dx"),
        ("offset(dx: Length): Length =\n  if true\n    min(d§", "dx"),
        ("xs = for i in 0..3\n  if i == 0\n    point(i§", "i"),
        ("offset(dx: Length): Length =\n  step = 1mm\n  §", "step"),
    ] {
        let results = complete(source);
        assert!(
            labels(&results).contains(&name),
            "{name} missing in {source}"
        );
    }
    for source in [
        "s = size(3mm, 2mm)\nx = point(s.§)",
        "s = size(3mm, 2mm)\nx = point(s.§",
        "s = size(3mm, 2mm)\nx = point(s.§, 4mm)\nemit []",
    ] {
        assert_eq!(labels(&complete(source)), ["h", "w"], "{source}");
    }
    assert!(complete("// no suggestions§").is_null());
    assert!(complete("x = \"a§\"").is_null());
}

#[test]
fn typed_locals_and_inputs_respect_function_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let run = |s, m| probe(dir.path(), "main.pf", s, m);
    let hidden = "input w: Length = 2mm\nf(dx: Length): Length = dx + w§\nemit []";
    assert!(!labels(&run(hidden, "completion")).contains(&"w"));
    assert!(run(hidden, "definition").is_null());
    let source = "input w: Length = 2mm\nstock = flat(size(w, w))\nemit [part(st§ock, front = ";
    assert!(
        run(source, "hover")["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("Blank")
    );
    let source = "xs = for i in 0..3\n  point(i§ * 2mm, 0mm)\nemit []";
    assert!(
        run(source, "hover")["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("Int")
    );

    let doc = uri(&dir.path().join("scopes.pf"));
    let mut refs = request(1, "references", &doc, 0, 6);
    refs["params"]["context"] = json!({"includeDeclaration":false});
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(
            &doc,
            "input w: Length = 2mm\nf(w: Length): Length = w + w\nx = f(w)\nemit []",
        ),
        refs,
    ]);
    let uses = replies.last().unwrap()["result"].as_array().unwrap();
    assert_eq!(uses.len(), 1);
    assert_eq!(uses[0]["range"]["start"], json!({"line":2,"character":6}));
}

#[test]
fn complete_literals_and_replace_the_suffix_after_the_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let complete = |s| probe(dir.path(), "demo.pf", s, "completion");
    let value = complete("input enabled: Bool = §");
    assert_eq!(labels(&value), ["true", "false"]);
    let result = complete("input w: Le§ngth = 2mm\nemit []");
    let length = result
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["label"] == "Length")
        .unwrap();
    assert_eq!(length["textEdit"]["newText"], "Length");
    assert_eq!(length["textEdit"]["range"]["end"]["character"], 15);
    let dim = complete("p = point(1.25e-2m§, 7mm)");
    assert_eq!(labels(&dim), ["mm"]);
    assert_eq!(dim[0]["textEdit"]["range"]["start"]["character"], 17);
    assert_eq!(labels(&complete("a = 90de§")), ["deg"]);
    assert_eq!(
        labels(&probe(dir.path(), "demo.pm", "  margin 4p§", "completion")),
        ["pt"]
    );
    assert!(complete("// 90de§").is_null());
    assert!(complete("s = \"2m§\"").is_null());
    assert!(!labels(&complete("v = v§")).contains(&"v"));
}

#[test]
fn quoted_paths_follow_the_document_and_workspace() {
    use unicode_normalization::UnicodeNormalization;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("Cafe\u{301}.pf"), "").unwrap();
    std::fs::write(root.join("src/main.pf"), "").unwrap();
    std::fs::write(root.join("src/size.pf"), "").unwrap();
    std::fs::write(root.join("src/size.txt"), "").unwrap();
    let complete = |s| probe(root, "src/main.pf", s, "completion");
    let results = complete("from . import §");
    assert_eq!(labels(&results), ["size"]);
    assert_eq!(results[0]["textEdit"]["newText"], "size");
    let results = probe(root, "print.pm", "entry Card \"Café§", "completion");
    let path = results[0]["textEdit"]["newText"].as_str().unwrap();
    assert_eq!(path.nfc().collect::<String>(), "Café.pf\"");
    assert_eq!(labels(&complete("from ... import §")), Vec::<&str>::new());
    assert_eq!(
        labels(&probe(
            root,
            "print.pm",
            "entry Card \"src/si§\"",
            "completion"
        )),
        ["src/size.pf"]
    );
}
