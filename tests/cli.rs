use std::process::{Command, Output};

#[test]
fn check_does_not_evaluate_or_consume_artwork() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("lazy.pf");
    std::fs::write(
        &file,
        r#"width = art.svg("absent.svg").width
failure = 1 / 0
emit []"#,
    )
    .unwrap();
    let out = prtm(&["check", file.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("lazy.pf: check passed"));
    assert!(out.stderr.is_empty());
    let tag = "tests/fixtures/tag/tag.pf";
    assert!(!prtm(&["check", tag]).status.success());
    assert!(
        Command::new(env!("CARGO_BIN_EXE_prtm"))
            .current_dir("tests/fixtures")
            .args(["check", "--entry", "tag"])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn standalone_build_lists_files_on_stdout() {
    let dir = tempfile::tempdir().unwrap();
    let source = "emit [part(paper.flat((20mm, 20mm)), front = [draw.fill(paper.disk((10mm, 10mm), 3mm), color.black())])]";
    std::fs::write(dir.path().join("card.pf"), source).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_prtm"))
        .current_dir(dir.path())
        .args(["build", "card.pf"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(result.stderr.is_empty());
    assert_eq!(
        String::from_utf8(result.stdout).unwrap().trim(),
        std::path::Path::new("build")
            .join("card.pdf")
            .to_str()
            .unwrap()
    );
}

#[test]
fn check_and_build_report_the_same_unicode_coordinates() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Café proof.pf");
    for (line, diagnostic) in [
        (r#"tag = "🟦♣" @"#, "1:12: invalid character"),
        ("width = 100mm;", "1:14: expected a newline"),
        (
            "width = 100mm + 15deg",
            "1:9: invalid operand types: Length + Angle",
        ),
    ] {
        for (bom, newline) in [
            ("", "\n"),
            ("", "\r\n"),
            ("\u{feff}", "\n"),
            ("\u{feff}", "\r\n"),
        ] {
            std::fs::write(&file, format!("{bom}{line}{newline}emit []")).unwrap();
            for command in ["check", "build"] {
                let out = prtm(&[command, file.to_str().unwrap()]);
                assert_eq!(out.status.code(), Some(1));
                assert!(out.stdout.is_empty());
                assert_eq!(
                    String::from_utf8_lossy(&out.stderr).trim_end(),
                    format!("Café proof.pf:{diagnostic}"),
                    "{command}, BOM {bom:?}, newline {newline:?}"
                );
            }
        }
    }
    assert!(!dir.path().join("build").exists());
}

#[test]
fn fixed_fragment_rejects_two_pages_only_when_rendering() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("pages.typ"),
        include_str!("fixtures/measure/pages.typ"),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("card.pf"),
        r#"face = [draw.path((0mm, 0mm), [draw.line((58mm, 0mm)), draw.line((0mm, 20mm))], closed = true)]
label = art.typst("pages.typ", size = (58mm, 20mm))
emit [part(form.fold([face]), front = [label.layer])]"#,
    )
    .unwrap();
    let run = |target| {
        Command::new(env!("CARGO_BIN_EXE_prtm"))
            .current_dir(dir.path())
            .args(["build", "card.pf", "--view", target])
            .output()
            .unwrap()
    };
    let cut = run("tool");
    assert!(
        cut.status.success(),
        "{}",
        String::from_utf8_lossy(&cut.stderr)
    );
    let artwork = run("artwork");
    let error = String::from_utf8_lossy(&artwork.stderr);
    let expected = if cfg!(feature = "typeset") {
        "2 pages"
    } else {
        "--features typeset"
    };
    assert!(
        !artwork.status.success() && error.contains(expected),
        "{error}"
    );
}

fn prtm(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_prtm"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn usage_errors_are_reported_before_opening_the_design() {
    for args in [
        vec!["build", "--view", "unknown"],
        vec!["build", "--standalone", "card.pf"],
        vec!["build", "--bind", "bad"],
        vec!["build", "--target", "print"],
        vec!["metadata"],
    ] {
        let out = prtm(&args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.is_empty());
    }
}
