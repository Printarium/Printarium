use super::*;

#[test]
fn complete_dotted_modules_relative_folders_and_library_packages() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("book/tools")).unwrap();
    std::fs::write(root.join("book/tools/layout.pf"), "").unwrap();
    std::fs::write(root.join("book/tools/bad-name.pf"), "").unwrap();
    std::fs::write(root.join("book/tools/from.pf"), "").unwrap();
    std::fs::write(root.join("book/tools/other.txt"), "").unwrap();
    std::fs::write(root.join("shared.pf"), "").unwrap();
    let complete = |s| probe(root, "book/main.pf", s, "completion");
    assert_eq!(labels(&complete("import §")), ["std", "tools"]);
    assert_eq!(labels(&complete("import tools.§")), ["layout"]);
    assert_eq!(labels(&complete("from .tools import §")), ["layout"]);
    assert_eq!(labels(&complete("from .. import §")), ["shared"]);
    assert_eq!(labels(&complete("from ... import §")), Vec::<&str>::new());
    assert_eq!(labels(&complete("from tools i§")), ["import"]);
    assert_eq!(labels(&complete("import tools.layout §")), ["as"]);
    assert_eq!(
        labels(&complete("import tools.layout as t, std.layout.§")),
        ["align", "pose"]
    );
    assert_eq!(
        labels(&complete("from std.binding import §")),
        ["perfect", "saddle"]
    );
    assert!(complete("// import tools.§").is_null());
}

#[test]
fn from_lists_offer_only_public_members_and_replace_the_current_token() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("shapes")).unwrap();
    std::fs::write(root.join("shapes/ignored.pf"), "").unwrap();
    std::fs::write(root.join("shapes.pf"),
        "type Box(width: Length)\ntype Tag = some(Int) | none | _internal\ntype _Private = hidden(Int)\nscale(n: Int): Int = n\n_skip(): Int = 0").unwrap();
    let complete = |s| probe(root, "main.pf", s, "completion");
    let all = complete("from shapes import §");
    assert_eq!(labels(&all), ["Box", "Tag", "none", "scale", "some"]);
    let list =
        complete("from shapes import (\n  Box as Rect, // Box() wraps a length\n  some\n  §\n)");
    assert_eq!(labels(&list), ["Tag", "none", "scale"]);
    let replace = complete("from shapes import Box, sc§oops");
    assert_eq!(labels(&replace), ["scale"]);
    assert_eq!(replace[0]["textEdit"]["newText"], "scale");
    assert_eq!(replace[0]["textEdit"]["range"]["end"]["character"], 30);
    assert_eq!(
        labels(&complete("from shapes import Box as §")),
        Vec::<&str>::new()
    );
    assert!(complete("from shapes import Box // §").is_null());
}

#[test]
fn import_completion_and_call_snippets_follow_unsaved_modules() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("helpers.pf");
    std::fs::write(&path, "old(): Int = 0").unwrap();
    let completions = |text: &str| {
        let doc = uri(&root.join("main.pf"));
        let replies = session(&[
            json!({"id":0,"method":"initialize","params":{"rootUri":uri(root),
                "capabilities":{"textDocument":{"completion":{"completionItem":{"snippetSupport":true}}}}}}),
            open(
                &uri(&path),
                "bump(count: Int, step: Int = 1): Int = count + step",
            ),
            open(&doc, text),
            request(
                1,
                "completion",
                &doc,
                text.matches('\n').count(),
                text.rsplit('\n').next().unwrap().len(),
            ),
        ]);
        replies.last().unwrap()["result"].clone()
    };
    let imports = completions("from helpers import ");
    assert_eq!(labels(&imports), ["bump"]);
    assert_eq!(imports[0]["textEdit"]["newText"], "bump");
    assert!(imports[0].get("insertText").is_none());
    let values = completions("from helpers import bump as advance\nx = adv");
    let item = values
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["label"] == "advance")
        .unwrap();
    assert_eq!(item["insertText"], "advance(${1:count})$0");
    let members = completions("from . import helpers as h\nx = h.");
    assert_eq!(labels(&members), ["bump"]);
    assert_eq!(members[0]["insertText"], "bump(${1:count})$0");
}

#[test]
fn selected_aliases_keep_signatures_type_completion_and_source_documentation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = root.join("tools.pf");
    std::fs::write(&file,
        "type Row(width: Length)\n// Compute the adjusted width.\nmeasure(x: Length, extra: Length = 2mm): Length = x + extra\nunused(): Int = 4").unwrap();
    let run = |text: &str, method| {
        probe(
            root,
            "main.pf",
            &format!("from tools import (measure as trim, Row as Strip)\n{text}"),
            method,
        )
    };
    let types = run("identity(s: §", "completion");
    assert!(labels(&types).contains(&"Strip"));
    for name in ["trim", "measure", "Row", "unused", "tools"] {
        assert!(!labels(&types).contains(&name));
    }
    let values = run("x = §", "completion");
    assert!(labels(&values).contains(&"trim"));
    assert!(!labels(&values).contains(&"measure"));
    let info = run("x = trim(1mm, ex§", "signatureHelp");
    assert_eq!(info["activeParameter"], 1, "{info}");
    assert_eq!(
        info["signatures"][0]["label"],
        "trim(x: Length, extra: Length = 2mm): Length"
    );
    let params = run("x = trim(1mm, ex§", "completion");
    assert_eq!(params[0]["label"], "extra");
    let target = run("x = trim(1mm, ex§tra = 3mm)\nemit []", "definition");
    assert_eq!(target["uri"], uri(&file));
    assert_eq!(target["range"]["start"], json!({"line":2,"character":19}));
    let hover = run("x = tr§im(2mm)\nemit []", "hover");
    let docs = hover["contents"]["value"].as_str().unwrap();
    assert!(
        docs.contains("Compute the adjusted width.") && docs.contains("trim(x)"),
        "{docs}"
    );
    let record = run("s = Strip(§", "signatureHelp");
    assert_eq!(
        record["signatures"][0]["parameters"][0]["label"],
        "width: Length"
    );
}

#[test]
fn imported_standard_function_examples_follow_local_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let hover = |s| probe(dir.path(), "main.pf", s, "hover");
    for marked in [
        "from std.binding.saddle import order as arrange\nxs = arr§ange(8)\nemit []",
        "from std.binding.saddle import or§der as arrange",
        "from std.binding.saddle import order as arr§ange",
    ] {
        let response = hover(marked);
        let docs = response["contents"]["value"].as_str().unwrap();
        assert!(
            docs.contains("page index pairs") && docs.contains("arrange(8)"),
            "{docs}"
        );
    }
}
