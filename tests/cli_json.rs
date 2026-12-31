//! Machine-readable results follow the same check and publication boundaries as text output.
mod cli_result;
use serde_json::{Value, json};
use std::{fs, path::Path};
use tempfile::{TempDir, tempdir};

fn card() -> TempDir {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("fold.pf"), include_str!("fixtures/fold.pf")).unwrap();
    fs::write(
        dir.path().join("geometry.pf"),
        include_str!("fixtures/geometry.pf"),
    )
    .unwrap();
    dir
}

fn run(root: &Path, command: &str, ok: bool) -> Value {
    let data = cli_result::run(root, [command], ok);
    assert_eq!(data["phase"], command);
    assert_eq!(
        data["diagnostics"].as_array().unwrap().len(),
        usize::from(!ok)
    );
    data
}

#[test]
fn imported_source_has_its_own_unicode_range() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("Café proof/nested")).unwrap();
    fs::write(
        root.join("Café proof/nested/geometry.pf"),
        "\u{feff}// module\r\ntag = \"🟦♣\" @",
    )
    .unwrap();
    fs::write(
        root.join("Café proof/card.pf"),
        "import nested.geometry as g\nemit []",
    )
    .unwrap();
    fs::write(
        root.join("Printarium.pm"),
        "entry card \"Café proof/card.pf\"",
    )
    .unwrap();
    for command in ["check", "build"] {
        let data = run(root, command, false);
        assert_eq!(data["files"], json!([]));
        assert_eq!(
            data["diagnostics"][0],
            json!({
                "entry": "card", "code": "source", "path": "Café proof/nested/geometry.pf",
                "start": {"line": 2, "column": 12}, "end": {"line": 2, "column": 13},
                "message": "invalid character"
            })
        );
    }
    assert!(!root.join("build").exists());
}

#[test]
fn failed_entry_preserves_the_whole_batch() {
    let dir = card();
    let root = dir.path();
    fs::write(
        root.join("Printarium.pm"),
        r#"entry A "fold.pf"
entry B "other.pf""#,
    )
    .unwrap();
    fs::copy(root.join("fold.pf"), root.join("other.pf")).unwrap();
    let first = run(root, "build", true);
    assert_eq!(first["files"].as_array().unwrap().len(), 4);
    let bytes = |v: &Value| fs::read(root.join("build").join(v["path"].as_str().unwrap())).unwrap();
    let before: Vec<_> = first["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(bytes)
        .collect();
    fs::write(root.join("other.pf"), "emit []").unwrap();
    let next = run(root, "build", false);
    assert_eq!(next["published"], false);
    assert_eq!(next["files"], json!([]));
    assert_eq!(
        before,
        first["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(bytes)
            .collect::<Vec<_>>()
    );
}
