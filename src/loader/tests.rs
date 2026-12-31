use super::*;
use std::fs;
use tempfile::tempdir;

const MAIN: &str = "emit []";

#[test]
fn named_imports_keep_their_defining_types_and_variant_tags() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("tools")).unwrap();
    fs::write(
        root.join("tools/marks.pf"),
        r#"type Shape = Dot(Length) | Empty
type Box[A](value: A)
make(w: Length = 6mm): Box[Shape] = Box(Dot(w))
"#,
    )
    .unwrap();
    let path = root.join("main.pf");
    fs::write(&path, r#"import tools.marks
from tools import marks as other
from tools.marks import (Box as Holder, Shape as Stamp, Dot as Circle, Empty as BlankShape, make as makeStamp)
from std.layout import align
from std.layout.align import fit
width(s: Stamp): Length =
  match s
    Circle(w) => w
    BlankShape => 1mm
read(h: Holder[marks.Shape]): Length = width(h.value)
require read(makeStamp()) == 6mm, "default"
require width(other.Dot(7mm)) == 7mm, "qualified constructor"
require read(Holder(BlankShape)) == 1mm, "nullary alias"
page = frame(size(12mm, 8mm), [])
emit [frame(page.size, [fit(page, point(0mm, 0mm), page.size)])]"#).unwrap();
    let p = load(&path, None).unwrap();
    let entry = &p.modules[0];
    assert_eq!(entry.imports["marks"], entry.imports["other"]);
    assert_eq!(entry.items["makeStamp"].0, entry.imports["marks"]);
    assert_eq!(entry.items["fit"].0, entry.imports["align"]);
    assert!(!entry.imports.contains_key("Holder"));
    assert_eq!(crate::eval::evaluate(&p).unwrap().len(), 1);
}

#[test]
fn imports_respect_access_limits_and_report_the_offending_name() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("a")).unwrap();
    fs::write(root.join("a/sub.pf"), "twice(x: Int): Int = x * 2").unwrap();
    fs::write(
        root.join("a.pf"),
        "type _Secret = Hidden\n_private(): Int = 0\nsizeOf(): Int = 1",
    )
    .unwrap();
    fs::write(root.join("b.pf"), "from a import sizeOf").unwrap();
    let path = root.join("main.pf");
    for (statement, token, expected) in [
        ("from a import _private as test", "_private", "private"),
        ("from a import Hidden", "Hidden", "private"),
        (
            "from a import Missing\nf(x: Missing): Missing = x",
            "Missing",
            "does not export",
        ),
        (
            "from a import sizeOf, missing",
            "missing",
            "does not export",
        ),
        ("from b import sizeOf", "sizeOf", "does not export"),
        ("from a import sub", "sub", "does not export"),
        (
            "from a import sizeOf as pick\nimport b as pick",
            "pick",
            "duplicate import",
        ),
        ("from a import sizeOf as __prelude", "__prelude", "reserved"),
        ("from ..other import helper", "..other", "project root"),
        (
            "import std.layout.unknown",
            "std.layout.unknown",
            "unknown library module",
        ),
    ] {
        let source = format!("{statement}\nemit []");
        fs::write(&path, &source).unwrap();
        let err = load(&path, None)
            .and_then(|p| crate::check::check(&p))
            .unwrap_err();
        assert!(err.message.contains(expected), "{source}: {err}");
        assert_eq!(&source[err.span.start..err.span.end], token);
        assert_eq!(
            err.start.line,
            if expected == "duplicate import" { 2 } else { 1 }
        );
    }
    fs::write(&path, "import a.sub as s\nx = s.twice(4)\nemit []").unwrap();
    crate::check::check(&load(&path, None).unwrap()).unwrap();
}

#[test]
fn portable_paths_are_lexical_and_relative_to_the_module() {
    let module = Path::new("Café books/label.pf");
    assert_eq!(
        asset_path(module, "../art/./e\u{301}.svg").unwrap(),
        Path::new("art/é.svg")
    );
    assert_eq!(
        asset_path(module, "../src/a/../b.svg").unwrap(),
        Path::new("src/b.svg")
    );
    for name in [
        "",
        "/p",
        "C:/p",
        "//host/p",
        "file:///p",
        "../../Café books/p",
        "a/",
        "a/.",
        "a//b",
        "a\\b",
        "a./b",
        "a /b",
        "a/b ",
        "nUl.typ",
        "aux .svg",
        "conin$",
        "COM0",
        "Lpt².txt",
        "p\t.png",
    ] {
        assert!(asset_path(module, name).is_err(), "{name:?}");
    }
    assert!(asset_path(module, "LPT123.svg").is_ok());
    assert_eq!(folded("Straße"), folded("STRASSE"));
}

#[test]
fn a_shared_module_needs_root_permission_but_no_artwork() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("Café folder");
    let entry = root.join("tag/tag.pf");
    for name in ["geometry.pf", "carton/ornament.pf", "tag/tag.pf"] {
        let file = root.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::copy(Path::new("tests/fixtures").join(name), file).unwrap();
    }
    assert!(
        load(&entry, None)
            .unwrap_err()
            .to_string()
            .contains("project root")
    );
    let result = load(&entry, Some(&root)).unwrap();
    assert_eq!(result.modules.len(), 4);
    let tag = &result.modules[0];
    assert_eq!(tag.path, Path::new("tag/tag.pf"));
    assert_eq!(
        result.modules[tag.imports["g"]].path,
        Path::new("geometry.pf")
    );
    assert_eq!(
        result.modules[tag.imports["motif"]].path,
        Path::new("carton/ornament.pf")
    );
    assert!(load(&entry, Some(&root.join("carton"))).is_err());
}

#[test]
fn import_graph_is_shared_detects_cycles_and_uses_unsaved_buffers() {
    let tmp = tempdir().unwrap();
    let a = tmp.path().join("entry.pf");
    let b = tmp.path().join("b.pf");
    let c = tmp.path().join("c.pf");
    fs::write(&a, MAIN).unwrap();
    let mut edits = HashMap::from([
        (
            a.clone(),
            r#"import b
from . import c
emit []"#
                .to_owned(),
        ),
        (b.clone(), "import c".to_owned()),
        (c.clone(), String::new()),
    ]);
    let result = load_with(&a, None, &edits).unwrap();
    assert_eq!(result.modules.len(), 4);
    assert_eq!(
        result.modules[0].imports["c"],
        result.modules[1].imports["c"]
    );
    edits.insert(c.clone(), "import b".to_owned());
    let err = load_with(&a, None, &edits).unwrap_err().to_string();
    assert!(err.contains("b.pf → c.pf → b.pf"), "{err}");
    edits.insert(c.clone(), MAIN.to_owned());
    assert!(
        load_with(&a, None, &edits)
            .unwrap_err()
            .to_string()
            .contains("emit")
    );
    assert_eq!(load(&a, None).unwrap().modules.len(), 2);
    assert!(!b.exists());
}

#[test]
fn editor_accepts_a_module_but_build_requires_an_entry() {
    let tmp = tempdir().unwrap();
    let file = tmp.path().join("lib.pf");
    fs::write(&file, "").unwrap();
    assert!(load(&file, None).is_err());
    assert!(load_document(&file, None, &HashMap::new()).is_ok());
    let edits = HashMap::from([(file.clone(), "v = ;".to_owned())]);
    let err = load_document(&file, None, &edits).unwrap_err();
    assert_eq!((err.start.utf16, err.end.utf16), (4, 5));
}

#[test]
fn a_language_directive_is_invalid_at_the_first_token() {
    let source = "\u{feff}// Comment\r\nlanguage \"0.2\"\nemit []";
    let d = parse_module("demo.pf".into(), source.into(), false).unwrap_err();
    assert_eq!(&source[d.span.start..d.span.end], "language");
    assert_eq!((d.start.line, d.start.column, d.start.utf16), (2, 1, 0));
    assert_eq!((d.end.line, d.end.column, d.end.utf16), (2, 9, 8));
}

#[test]
fn unsaved_name_conflicts_only_affect_reachable_paths() {
    let tmp = tempdir().unwrap();
    let file = tmp.path().join("entry.pf");
    let edits = HashMap::from([
        (file.clone(), MAIN.to_owned()),
        (tmp.path().join("Straße.pf"), String::new()),
        (tmp.path().join("STRASSE.pf"), String::new()),
    ]);
    assert!(load_with(&file, None, &edits).is_ok());
    let collision = load_document(&tmp.path().join("Straße.pf"), None, &edits).unwrap_err();
    assert!(collision.to_string().contains("conflict"));
}

#[test]
fn filesystem_names_require_correct_case_and_unambiguous_unicode() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("e\u{301}.pf"), MAIN).unwrap();
    assert_eq!(
        load(&root.join("é.pf"), None).unwrap().modules[0].path,
        Path::new("é.pf")
    );
    assert!(load(&root.join("É.pf"), None).is_err());
    let first = root.join("Straße.pf");
    let second = root.join("STRASSE.pf");
    fs::write(&first, MAIN).unwrap();
    fs::write(&second, MAIN).unwrap();
    if same_file::is_same_file(&first, &second).unwrap() {
        // Some volumes fold ß to SS and retain just the first spelling.
        assert!(load(&first, None).is_ok());
        assert!(load(&second, None).is_err());
    } else {
        let err = load(&first, None).unwrap_err().to_string();
        assert!(err.contains("conflict"), "{err}");
    }
}

#[cfg(unix)]
#[test]
fn symlinks_are_forbidden_even_when_their_target_is_inside_the_root() {
    use std::os::unix::fs::symlink;
    let tmp = tempdir().unwrap();
    let real = tmp.path().join("real.pf");
    let link = tmp.path().join("entry.pf");
    fs::write(&real, MAIN).unwrap();
    symlink(real, &link).unwrap();
    assert!(load(&link, None).is_err());
    let edit = HashMap::from([(link.clone(), MAIN.to_owned())]);
    assert!(load_with(&link, None, &edit).is_err());
    let logical = Path::new("entry.pf");
    assert!(resolve_path(tmp.path(), logical).is_err());
    assert!(Assets::new(tmp.path()).unwrap().read(logical).is_err());
}

#[test]
fn resolve_path_preserves_actual_spelling_for_publication() {
    let tmp = tempdir().unwrap();
    let disk = tmp.path().join("art e\u{301}/e\u{301}.pf");
    fs::create_dir(disk.parent().unwrap()).unwrap();
    fs::write(&disk, MAIN).unwrap();
    let nfc = Path::new("art é/é.pf");
    let program = load(&tmp.path().join(nfc), Some(tmp.path())).unwrap();
    let actual = resolve_path(&program.root, &program.modules[0].path).unwrap();
    assert_eq!(actual, fs::canonicalize(&disk).unwrap());
    assert!(actual.is_absolute());
}

#[test]
fn bytes_are_cached_by_logical_name_and_charged_once() {
    let tmp = tempdir().unwrap();
    let bytes = [0xff, 0, 0x0f, 1];
    let disk = tmp.path().join("e\u{301}.png");
    fs::write(&disk, bytes).unwrap();
    fs::write(tmp.path().join("other.svg"), b"data").unwrap();
    let mut job = Assets::with_limit(tmp.path(), bytes.len()).unwrap();
    assert_eq!(job.paths().count(), 0);
    let first = job.read(Path::new("é.png")).unwrap();
    assert_eq!(&*first, bytes);
    fs::write(&disk, b"new").unwrap();
    let second = job.read(Path::new("e\u{301}.png")).unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &second));
    let err = job.read(Path::new("other.svg")).unwrap_err();
    assert!(err.contains("input byte limit") && err.contains("other.svg"));
    assert_eq!(
        job.paths().collect::<Vec<_>>(),
        [fs::canonicalize(&disk).unwrap()]
    );
    assert_eq!(
        &*Assets::new(tmp.path())
            .unwrap()
            .read(Path::new("é.png"))
            .unwrap(),
        b"new"
    );
}

#[test]
fn bytes_require_an_unambiguous_logical_file_under_root() {
    let tmp = tempdir().unwrap();
    let disk = tmp.path().join("art.svg");
    fs::write(&disk, b"art").unwrap();
    let mut job = Assets::new(tmp.path()).unwrap();
    for path in [
        disk.as_path(),
        Path::new("../art.svg"),
        Path::new("ART.svg"),
        Path::new("NUL.raw"),
        Path::new(""),
        Path::new("."),
    ] {
        assert!(job.read(path).is_err(), "{path:?}");
        assert!(resolve_path(tmp.path(), path).is_err(), "{path:?}");
    }
    assert_eq!(job.paths().count(), 0);
}
