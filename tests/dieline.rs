use lopdf::{Document, content::Content};
use std::{fs, path::Path};
use tempfile::tempdir;

mod cli_result;
mod view;

#[test]
fn only_complete_packages_replace_previous_results() {
    let root = tempdir().unwrap();
    let entry = root.path().join("Café layout.pf");
    let out = root.path().join("tool");
    let source = include_str!("fixtures/recursion.pf");
    fs::write(&entry, source).unwrap();
    let run = |ok| view::run(&entry, &out, "tool", ok);
    run(true);
    let pdf = out.join("part-1-tool.pdf");
    let old = fs::read(&pdf).unwrap();
    run(true);
    fs::write(&entry, "emit []").unwrap();
    run(false);
    assert_eq!(fs::read(&pdf).unwrap(), old);
    fs::write(&entry, source.replace("count(6)", "count(7)")).unwrap();
    run(true);
    assert_ne!(fs::read(&pdf).unwrap(), old);
    fs::write(&pdf, b"hand edited").unwrap();
    run(false);
    assert_eq!(fs::read(&pdf).unwrap(), b"hand edited");
}

#[test]
fn read_pages_and_cut_lengths_from_actual_vector_operators() {
    for (sample, sizes) in [
        ("fold", vec![(100., 60., 320., 60.)]),
        ("box", vec![(130., 120., 500., 390.)]),
        (
            "carton/flat",
            vec![(150., 128., 596., 636.), (14., 10., 48., 0.)],
        ),
        ("hinge", vec![(60., 30., 180., 20.)]),
        ("tag/tag", vec![(55., 90., 290., 0.)]),
    ] {
        let temp = tempdir().unwrap();
        let out = temp.path().join("result");
        let key = Path::new(sample).file_name().unwrap();
        view::run(Path::new(key), &out, "tool", true);
        let folder = out;
        assert_eq!(fs::read_dir(&folder).unwrap().count(), sizes.len());
        for (index, (w, h, cut, crease)) in sizes.into_iter().enumerate() {
            let pdf = Document::load(folder.join(if sample == "carton/flat" {
                ["body-tool.pdf", "tape-tool.pdf"][index]
            } else {
                "part-1-tool.pdf"
            }))
            .unwrap();
            let id = pdf.get_pages()[&1];
            let page = pdf.get_dictionary(id).unwrap();
            let mm = |x: &lopdf::Object| f64::from(x.as_float().unwrap()) * 25.4 / 72.;
            let t = page.get(b"TrimBox").unwrap().as_array().unwrap();
            assert!((mm(&t[2]) - mm(&t[0]) - w).abs() < 0.002);
            assert!((mm(&t[3]) - mm(&t[1]) - h).abs() < 0.002);
            let properties = page
                .get(b"Resources")
                .unwrap()
                .as_dict()
                .unwrap()
                .get(b"Properties")
                .unwrap()
                .as_dict()
                .unwrap();
            let mut kind = Vec::new();
            let mut start = (0., 0.);
            let mut cuts = 0.;
            let mut folds = 0.;
            let mut curves = 0;
            for op in Content::decode(&pdf.get_page_content(id))
                .unwrap()
                .operations
            {
                let a = &op.operands;
                match op.operator.as_str() {
                    "BDC" => {
                        let oid = properties
                            .get(a[1].as_name().unwrap())
                            .unwrap()
                            .as_reference()
                            .unwrap();
                        kind = pdf
                            .get_dictionary(oid)
                            .unwrap()
                            .get(b"Name")
                            .unwrap()
                            .as_str()
                            .unwrap()
                            .to_vec();
                    }
                    "m" => start = (mm(&a[0]), mm(&a[1])),
                    "l" => {
                        let next = (mm(&a[0]), mm(&a[1]));
                        let d = (next.0 - start.0).hypot(next.1 - start.1);
                        if kind == b"cut" {
                            cuts += d;
                        }
                        if kind == b"crease" {
                            folds += d;
                        }
                        start = next;
                    }
                    "c" => {
                        curves += 1;
                        start = (mm(&a[4]), mm(&a[5]));
                    }
                    "Do" | "BT" => panic!("unexpected artwork"),
                    _ => (),
                }
            }
            assert!((cuts - cut).abs() < 0.002, "{sample}: {cuts}");
            assert!((folds - crease).abs() < 0.002);
            match (sample, index) {
                ("carton/flat", 0) => assert_eq!(curves, 1),
                ("hinge" | "tag/tag", _) => assert!(curves >= 16),
                _ => assert_eq!(curves, 0),
            }
        }
    }
}

#[test]
fn fixed_requests_are_not_opened_by_the_structural_target() {
    let root = tempdir().unwrap();
    let body = include_str!("fixtures/carton/flat.pf")
        .replace("from .. import geometry", "import geometry");
    fs::write(
        root.path().join("geometry.pf"),
        include_str!("fixtures/geometry.pf"),
    )
    .unwrap();
    fs::write(
        root.path().join("ornament.pf"),
        include_str!("fixtures/carton/ornament.pf"),
    )
    .unwrap();
    let entry = root.path().join("main.pf");
    fs::write(&entry, body).unwrap();
    let out = root.path().join("tool");
    view::run(&entry, &out, "tool", true);
    assert!(out.join("tape-tool.pdf").is_file());
}
