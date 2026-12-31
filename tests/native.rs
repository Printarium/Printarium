//! Exercise complete projects through the public CLI. No private assets are required.
mod cli_result;
#[path = "../src/icc/fixtures.rs"]
#[allow(dead_code)]
mod fixtures;
use serde_json::{Value, json};
use std::{fs, path::Path};
use tempfile::TempDir;

fn run(root: &Path, ok: bool) -> Value {
    cli_result::run(root, ["build"], ok)
}

fn build(name: &str) -> (TempDir, Value) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for f in fs::read_dir(Path::new("tests/fixtures/samples").join(name)).unwrap() {
        let f = f.unwrap();
        fs::copy(f.path(), root.join(f.file_name())).unwrap();
    }
    let icc = fixtures::exchange_profile();
    fs::write(root.join("lab.icc"), &icc).unwrap();
    let manifest = root.join("Printarium.pm");
    let pm = fs::read_to_string(&manifest).unwrap();
    if pm.contains("format pdf") {
        // The examples are portable. Exercise the same requests with an exchange profile.
        run(root, true);
        let exchange = pm.replace("format pdf", "format x4 demo");
        fs::write(manifest, format!("profile demo \"lab.icc\"\n{exchange}")).unwrap();
    }
    let data = run(root, true);
    for file in data["files"].as_array().unwrap() {
        let path = file["path"].as_str().unwrap();
        let bytes = fs::read(root.join("build").join(path)).unwrap();
        assert_eq!(bytes.len(), file["bytes"].as_u64().unwrap() as usize);
        if path.ends_with(".glb") {
            assert_eq!(bytes[..4], *b"glTF");
            assert_eq!(
                u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize,
                bytes.len()
            );
            let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
            let model: Value = serde_json::from_slice(&bytes[20..20 + len]).unwrap();
            assert!(model["meshes"].as_array().unwrap().len() >= 2);
            continue;
        }
        if file["format"] == "x4" {
            printarium::output_intent::inspect(&bytes, &icc).unwrap();
        }
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let pages = file["pages"].as_array().unwrap();
        assert_eq!(pdf.get_pages().len(), pages.len());
        for ((_, id), page) in pdf.get_pages().into_iter().zip(pages) {
            let dict = pdf.get_dictionary(id).unwrap();
            let trim = dict.get(b"TrimBox").unwrap().as_array().unwrap();
            for axis in 0..2 {
                let p = |i: usize| trim[i].as_float_f64().unwrap();
                let mm = (p(axis + 2) - p(axis)) * 25.4 / 72.;
                assert!(
                    (mm - page["trim_mm"][axis].as_f64().unwrap()).abs() < 0.002,
                    "{path}"
                );
            }
        }
    }
    (tmp, data["files"].clone())
}

#[test]
fn named_carton_preserves_material_and_contacts() {
    let (dir, files) = build("carton");
    assert_eq!(files.as_array().unwrap().len(), 8);
    assert_eq!(
        files[0]["pages"][0]["trim_mm"],
        json!([148.141592, 126.691592])
    );
    assert_eq!(files[1]["pages"][0]["trim_mm"], json!([13.948496, 10.]));
    assert_eq!(files[4]["pages"][0]["bindings"][0]["kind"], "glue");
    assert_eq!(files[7]["path"], "model.glb");
    let main = dir.path().join("main.pf");
    let src = fs::read_to_string(&main).unwrap();
    fs::write(
        &main,
        src.replace("face(b, \"earL\")", "face(b, \"missing\")"),
    )
    .unwrap();
    assert!(
        run(dir.path(), false)["diagnostics"]
            .to_string()
            .contains("unknown panel missing")
    );
}

#[test]
fn mixed_labels_keep_their_slot_and_local_data() {
    let (dir, files) = build("decals");
    let pages = &files[0]["pages"];
    assert_eq!(pages[0]["tiles"][2]["key"], "c");
    assert_eq!(pages[0]["tiles"][2]["origin_mm"], json!([6., 6.]));
    assert_eq!(pages[1]["side"], "reverse");
    assert_eq!(pages[1]["trim_mm"], json!([106., 106.]));
    for (index, count) in [(2, 3), (3, 3), (4, 2), (5, 3)] {
        assert_eq!(
            files[index]["pages"][0]["bindings"]
                .as_array()
                .unwrap()
                .len(),
            count
        );
    }
    let frames = &files[5]["pages"][0]["bindings"];
    assert_eq!(frames[0]["operation"]["field"], "a/lot");
    assert_eq!(frames[2]["operation"]["field"], "c/lot");
    assert_eq!(
        frames[2]["operation"]["frame_mm"],
        json!([[24., 21.], [38., 35.]])
    );
    let p = dir.path().join("main.pf");
    let source = fs::read_to_string(&p).unwrap();
    fs::write(&p, source.replace("grid.some(ember)", "grid.none")).unwrap();
    let next = run(dir.path(), true);
    assert_eq!(
        next["files"][0]["pages"][0]["tiles"][1],
        pages[0]["tiles"][2]
    );
}

#[cfg(feature = "typeset")]
#[test]
fn booklet_preserves_reader_order_and_pads_two_slots() {
    let (_dir, files) = build("folio");
    assert_eq!(files[0]["pages"].as_array().unwrap().len(), 14);
    let order: Vec<Vec<_>> = files[1]["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|page| {
            page["placements"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["source_page"].as_u64().unwrap())
                .collect()
        })
        .collect();
    assert_eq!(
        order,
        vec![
            vec![1],
            vec![2],
            vec![14, 3],
            vec![4, 13],
            vec![12, 5],
            vec![6, 11],
            vec![10, 7],
            vec![8, 9]
        ]
    );
    assert_eq!(files[2]["pages"].as_array().unwrap().len(), 2);
    assert_eq!(files[3]["pages"][0]["bindings"][0]["kind"], "crease");
}

#[cfg(feature = "typeset")]
#[test]
fn natural_typesetting_reflows_the_hangtag_and_the_die() {
    let (_dir, files) = build("tag");
    let size = |i: usize| &files[i]["pages"][0]["trim_mm"];
    assert_eq!(size(0)[0], 70.);
    assert!((size(0)[1].as_f64().unwrap() - 48.128).abs() < 0.003);
    assert!((size(1)[1].as_f64().unwrap() - 66.585).abs() < 0.003);
    assert!(size(1)[1].as_f64().unwrap() > size(0)[1].as_f64().unwrap() + 10.);
    assert_eq!(size(1), size(2));
}

#[cfg(feature = "typeset")]
#[test]
fn tickets_collect_art_and_split_the_mask_and_tear() {
    let (_dir, files) = build("tickets");
    assert_eq!(files[0]["pages"].as_array().unwrap().len(), 3);
    for i in 1..=3 {
        assert_eq!(files[i]["path"], format!("tear/N-{:03}.pdf", i + 6));
        assert_eq!(files[i + 3]["path"], format!("coating/N-{:03}.pdf", i + 6));
        assert_eq!(files[i + 3]["role"], "mask");
        assert_eq!(files[i + 3]["pages"][0]["bindings"][0]["kind"], "scratch");
    }
}

#[test]
fn identical_mark_names_do_not_cross_sides() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let manifest = "entry Card \"sides.pf\"\nexport lines from Card.card\n  take perforate\nexport full from Card.card\n  take all";
    fs::write(root.join("Printarium.pm"), manifest).unwrap();
    let source = include_str!("fixtures/sides.pf");
    for pf in [
        source.to_owned(),
        source
            .replace(
                "trace(\"perforate\", [a])",
                "tool.trace(\"perforate\", [a], id = \"left\")",
            )
            .replace(
                "trace(\"perforate\", [z], side = side.reverse())",
                "tool.trace(\"perforate\", [z], side = side.reverse(), id = \"right\")",
            ),
    ] {
        fs::write(root.join("sides.pf"), pf).unwrap();
        let report = run(root, true);
        let path = root.join("build/lines.pdf");
        let pdf = lopdf::Document::load(&path).unwrap();
        assert_eq!(pdf.get_pages().len(), 2);
        for (i, (side, x, y, len)) in [("front", 5., 10., 10.), ("reverse", 20., 30., 15.)]
            .into_iter()
            .enumerate()
        {
            let page = &report["files"][0]["pages"][i];
            assert_eq!(page["side"], side);
            assert_eq!(page["bindings"].as_array().unwrap().len(), 1);
            let stream = pdf.get_page_content(pdf.get_pages()[&(i as u32 + 1)]);
            let content = lopdf::content::Content::decode(&stream).unwrap();
            let find = |name: &str| {
                content
                    .operations
                    .iter()
                    .find(|op| op.operator == name)
                    .unwrap()
                    .operands
                    .iter()
                    .map(|v| v.as_float_f64().unwrap())
                    .collect::<Vec<_>>()
            };
            let (m, a, b) = (find("cm"), find("m"), find("l"));
            let mm = 25.4 / 72.;
            assert!(((m[0] * a[0] + m[4]) * mm - x).abs() < 0.002);
            assert!(((m[3] * a[1] + m[5]) * mm - y).abs() < 0.002);
            assert!(((b[0] - a[0]) * m[0] * mm - len).abs() < 0.002);
        }
    }
    let before = fs::read(root.join("build/lines.pdf")).unwrap();
    fs::write(
        root.join("Printarium.pm"),
        manifest.replace("take perforate", "take missing"),
    )
    .unwrap();
    run(root, false);
    assert_eq!(fs::read(root.join("build/lines.pdf")).unwrap(), before);
}

#[test]
fn a_rust_design_and_a_pf_entry_use_the_same_backends() {
    use printarium::{artwork, eval, graphics::Resources, ir::*, loader};
    use std::sync::Arc;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plain.pf");
    fs::write(&file,"s = flat(size(10mm, 5mm))\nemit card = [part(s, front = [fill(s.region, rgb(\"#112233\"))])]").unwrap();
    let program = loader::load(&file, None).unwrap();
    let prepared = eval::prepare(&program).unwrap();
    let (w, h) = (10_000_000, 5_000_000);
    let region = vec![Arc::new(printarium::ir::Path {
        start: (0, 0),
        segments: vec![(w, 0), (w, h), (0, h), (0, 0)]
            .into_iter()
            .map(Segment::Line)
            .collect(),
        closed: true,
    })];
    let mut body = Part {
        id: Some("card".into()),
        faces: vec![region.clone()],
        ..Default::default()
    };
    body.front.layers.push(Arc::new(Layer::Fill {
        region,
        color: Color::Appearance(Appearance::Rgb([17, 34, 51])),
        overprint: false,
    }));
    let parts = [Arc::new(body)];
    let groups = [OutputGroup {
        name: "card".into(),
        range: 0..1,
        graphic: false,
    }];
    let model = DesignView {
        parts: &parts,
        groups: &groups,
    };
    let render = |view| {
        artwork::build(
            view,
            &mut Resources::new(dir.path()).unwrap(),
            artwork::Target::Proof,
        )
        .unwrap()
    };
    let (a, report) = render(model);
    let (b, actual) = render(prepared.view());
    assert_eq!(report, actual);
    assert_eq!(a[0].0, b[0].0);
    let content = |bytes: &[u8]| {
        let doc = lopdf::Document::load_mem(bytes).unwrap();
        doc.get_page_content(doc.get_pages()[&1])
    };
    assert_eq!(content(&a[0].1), content(&b[0].1));
}

#[test]
fn leading_graphics_do_not_shift_physical_contact_indices() {
    use printarium::{eval, ir::Check, loader};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/samples/carton");
    let entry = root.join("main.pf");
    let text = fs::read_to_string(&entry).unwrap().replace(
        "emit kit",
        "emit title = [frame(size(5mm, 5mm), [])]\nemit kit",
    );
    let p = loader::load_with(&entry, Some(&root), &[(entry.clone(), text)].into()).unwrap();
    let prepared = eval::prepare(&p).unwrap();
    let view = prepared.view();
    assert_eq!(
        view.ordered_items()
            .map(|(g, i, _)| (g.name.as_str(), i))
            .collect::<Vec<_>>(),
        [("title", 2), ("kit", 0), ("kit", 1)]
    );
    let assembly = view.materials();
    assert_eq!(assembly.len(), 2);
    assert_eq!(assembly[0].id.as_deref(), Some("body"));
    assert!(matches!(
        assembly[1].checks[0],
        Check::Contact { other: (0, _), .. }
    ));
}
