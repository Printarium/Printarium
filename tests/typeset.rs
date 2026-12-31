use std::process::Command;

#[test]
fn natural_dimensions_go_through_the_cli() {
    let root = tempfile::tempdir().unwrap();
    let source = r#"import geometry as g
mark = art.typst("mark.typ", inputs = ["style.typ"], params = [("name", "PINE")])
face = g.rect(0mm, 0mm, mark.width + 6mm, mark.height + 6mm)
emit [part(form.fold([face]), front = [g.at(mark.layer, 3mm, 3mm)])]"#;
    let entry = root.path().join("main.pf");
    let out = entry.with_extension("review");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_prtm"))
            .arg("build")
            .arg(&entry)
            .args(["--view", "tool", "--out"])
            .arg(&out)
            .output()
            .unwrap()
    };
    std::fs::write(
        root.path().join("geometry.pf"),
        include_bytes!("fixtures/geometry.pf"),
    )
    .unwrap();
    std::fs::write(
        root.path().join("style.typ"),
        include_bytes!("fixtures/measure/style.typ"),
    )
    .unwrap();
    std::fs::write(
        root.path().join("mark.typ"),
        include_bytes!("fixtures/measure/mark.typ"),
    )
    .unwrap();
    std::fs::write(&entry, source).unwrap();
    #[cfg(not(feature = "typeset"))]
    {
        let result = run();
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("--features typeset"));
        assert!(!out.exists());
    }
    #[cfg(feature = "typeset")]
    {
        let path = out.join("part-1-tool.pdf");
        for (name, width) in [("PINE", 16.864), ("PINE TREE", 28.869)] {
            std::fs::write(&entry, source.replace("PINE", name)).unwrap();
            let result = run();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(
                String::from_utf8(result.stdout).unwrap().trim(),
                path.to_str().unwrap()
            );
            let pdf = lopdf::Document::load(&path).unwrap();
            let page = pdf.get_dictionary(pdf.get_pages()[&1]).unwrap();
            let b = page.get(b"TrimBox").unwrap().as_array().unwrap();
            let mm = |i: usize| {
                (b[i + 2].as_float_f64().unwrap() - b[i].as_float_f64().unwrap()) * 25.4 / 72.
            };
            assert!((mm(0) - width).abs() < 0.002 && (mm(1) - 9.819).abs() < 0.002);
        }
        let before = std::fs::read(&path).unwrap();
        std::fs::write(
            &entry,
            source.replace("inputs = [\"style.typ\"]", "inputs = []"),
        )
        .unwrap();
        let result = run();
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("style.typ"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::write(&entry, source).unwrap();
        std::fs::write(
            root.path().join("mark.typ"),
            include_bytes!("fixtures/measure/pages.typ"),
        )
        .unwrap();
        let result = run();
        let error = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(1));
        assert!(error.contains("2 pages"), "{error}");
        assert_eq!(error.matches("mark.typ").count(), 1, "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
