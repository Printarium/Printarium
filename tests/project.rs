//! Project declarations, PM source locations, standalone builds and document resources.
mod cli_result;
#[path = "../src/icc/fixtures.rs"]
mod fixtures;
mod guide;
use cli_result::run;
use printarium::pm;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
use tempfile::tempdir;

const CARD: &str = r#"input w: Length = 12mm
sheet = flat(size(w, 8mm))
dot = fill(disk(point(4mm, 4mm), 1mm), color.black())
emit cards = [part(sheet, front = [dot])]"#;
const PROJECT: &str = r#"entry Small "card.pf"
entry Large "card.pf"
  w = 24mm
entry Review "card.pf"
  w = 36mm
export one from Small.cards
export two from Large.cards"#;

#[test]
fn published_guides_build_their_documented_file_sets() {
    for (source, example, pf, names) in [
        (
            include_str!("../README.md"),
            "folding-card",
            "card.pf",
            vec!["card.pdf", "scores.pdf"],
        ),
        (
            include_str!("../docs/guide/projects.md"),
            "projects",
            "card.pf",
            vec!["small.pdf", "large.pdf", "combined.pdf"],
        ),
        (
            include_str!("../docs/guide/outputs.md"),
            "outputs",
            "kit.pf",
            vec![
                "cards.pdf",
                "inserts.pdf",
                "outlines/first.pdf",
                "outlines/second.pdf",
                "combined.pdf",
            ],
        ),
    ] {
        let temp = tempdir().unwrap();
        let root = temp.path();
        let card = guide::example(source, &format!("{example}/{pf}"));
        let pm = guide::example(source, &format!("{example}/Printarium.pm"));
        if example == "folding-card" {
            let packaged = guide::example(
                include_str!("../docs/guide/install.md"),
                "packaged/Printarium.pm",
            );
            assert_eq!(
                card,
                include_str!("../skills/printarium/assets/card.pf").replace("\r\n", "\n")
            );
            assert_eq!(
                packaged,
                include_str!("../skills/printarium/assets/Printarium.pm").replace("\r\n", "\n")
            );
            assert!(pm.starts_with(&packaged));
        }
        fs::write(root.join(pf), card).unwrap();
        fs::write(root.join("Printarium.pm"), pm).unwrap();
        run(root, ["check"], true);
        let out = run(root, ["build"], true);
        assert_eq!(
            out["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["path"].as_str().unwrap())
                .collect::<Vec<_>>(),
            names
        );
        for name in names {
            let pdf = lopdf::Document::load(root.join("build").join(name)).unwrap();
            assert!(!pdf.get_pages().is_empty());
        }
        if example == "projects" {
            assert_eq!(out["files"][0]["pages"][0]["bleed"]["available_mm"], 3.);
            assert_eq!(
                out["files"][1]["pages"][0]["bleed"]["edges"]["right"]["available_mm"],
                4.
            );
        }
    }
}

#[test]
fn grammar_and_locations() {
    let path = Path::new("Printarium.pm");
    let d = pm::parse(path, &format!("\u{feff}// 紙\r\n{PROJECT}")).unwrap();
    assert_eq!(d.entries[1].inputs["w"], "24mm");
    assert_eq!(d.exports[0].group, "cards");
    assert!(d.exports[0].artwork());
    let err = pm::parse(
        path,
        "\u{feff}entry \"墨🟦\" \"a.pf\"\r\nexport foo from Missing.cards",
    )
    .unwrap_err();
    assert_eq!((err.start.line, err.start.column), (2, 17));
    for extra in [
        "entry Small \"x.pf\"",
        "entry Test \"../x.pf\"",
        "entry Test \"x.pf\"\n  width = 2mm + 3mm",
        "entry Test \"x.pf\"\n  width = 4mm\n    height = 1mm",
        "entry Test \"x.pf\"\n  width = 4mm\n  width = 5mm",
        "defaults {}",
        "deliver [Large]",
        "export one from Small.cards",
        "export \"../escaped\" from Small.cards",
        "export e from Unknown.cards",
        "export e from Small.cards\n  format x4 missing",
        "export e from Small.cards\n  map cut spot \"Red\" spot \"Other\"",
        "export e from Small.cards\n  map cut process \"Unknown\"",
        "export e from Small.cards\n  margin -3mm",
        "export e from Small.cards\n  bleed 3",
        "export e from Small.cards\n  take",
        "export e from Small.cards\n  take cut cut",
        "export e from Small.cards\n  files side",
        "export e from Small.cards\n  replace \"x.pdf\"",
    ] {
        assert!(
            pm::parse(path, &format!("{PROJECT}\n{extra}")).is_err(),
            "{extra}"
        );
    }
}

#[test]
fn incompatible_export_options_point_to_the_responsible_field() {
    let path = Path::new("Printarium.pm");
    for (fields, field, line) in [
        ("take cut\n  format glb", "take", 3),
        ("format glb\n  files item\n  margin 1mm", "files", 4),
        ("take cut\n  bleed 2mm", "bleed", 4),
        ("bleed 2mm\n  take cut", "bleed", 3),
        ("format mask-pdf", "format", 3),
        ("take art\n  format mask-pdf", "take", 3),
        ("format mask-pdf\n  take art", "take", 4),
        (
            "take masks\n  map glue layer \"Glue\"\n  format mask-pdf",
            "map",
            4,
        ),
    ] {
        let pm =
            format!("entry A \"card.pf\"\nexport e from A.cards\n  {fields}").replace('\n', "\r\n");
        let d = pm::parse(path, &pm).unwrap_err();
        assert_eq!(&pm[d.span.start..d.span.end], field, "{fields}");
        assert_eq!((d.start.line, d.start.column), (line, 3), "{fields}");
        assert_eq!(
            (d.end.line, d.end.column),
            (line, 3 + field.len()),
            "{fields}"
        );
    }
}

#[test]
fn explicit_projects_and_standalone_use_independent_inputs() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("card.pf"), CARD).unwrap();
    fs::write(root.join("Printarium.pm"), "invalid").unwrap();
    fs::write(root.join("press.pm"), PROJECT).unwrap();
    run(root, ["check"], false);
    run(root, ["check", "press.pm"], true);
    let plan = run(root, ["build", "press.pm", "--plan"], true);
    assert!(!root.join("build").exists());
    assert_eq!(plan["files"].as_array().unwrap().len(), 2);
    assert_eq!(plan["files"][1]["trim_mm"][0], 24.);
    assert_eq!(plan["entries"].as_array().unwrap().len(), 2);
    let solo = run(root, ["build", "card.pf", "--out", "single"], true);
    assert_eq!(solo["files"][0]["path"], "cards.pdf");
    assert_eq!(solo["files"][0]["trim_mm"][0], 12.);
    let model = run(
        root,
        ["build", "press.pm", "--entry", "Review", "--view", "model"],
        true,
    );
    let path = root.join(model["root"].as_str().unwrap()).join("model.glb");
    assert_eq!(&fs::read(path).unwrap()[..4], b"glTF");
    let published = run(root, ["build", "press.pm"], true);
    let prior = fs::read(root.join("build/two.pdf")).unwrap();
    assert_eq!(published["files"][1]["pages"], plan["files"][1]["pages"]);
    run(root, ["build", "press.pm", "--export", "one"], false);
    run(
        root,
        ["build", "press.pm", "--export", "one", "--out", "build"],
        false,
    );
    run(root, ["build", "press.pm", "--entry", "Review"], false);
    let selected = run(
        root,
        ["build", "press.pm", "--export", "two", "--out", "proof"],
        true,
    );
    assert_eq!(selected["files"].as_array().unwrap().len(), 1);
    assert_eq!(selected["files"][0]["path"], "two.pdf");
    assert_eq!(fs::read(root.join("proof/two.pdf")).unwrap(), prior);
    fs::write(
        root.join("press.pm"),
        PROJECT.replace("Large.cards", "Large.bad"),
    )
    .unwrap();
    let invalid = run(root, ["check", "press.pm"], false);
    assert_eq!(invalid["diagnostics"][0]["start"]["line"], 7);
    run(root, ["build", "press.pm"], false);
    assert_eq!(fs::read(root.join("build/two.pdf")).unwrap(), prior);
}

#[test]
fn processing_layers_cannot_shrink_equal_media_and_bleed_boxes() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("card.pf"),
        r##"sheet = flat(size(80mm, 50mm))
ground = fill(sheet.region, spot("Lake Blue", "#12659A"))
dot = fill(disk(point(20mm, 25mm), 7mm), color.black())
emit card = [part(sheet, front = [draw.bleed(ground), dot])]"##,
    )
    .unwrap();
    fs::write(root.join("demo.icc"), fixtures::exchange_profile()).unwrap();
    fs::write(
        root.join("Printarium.pm"),
        r#"entry Card "card.pf"
profile demo "demo.icc"
export pass from Card.card
  take art cut
  format x4 demo
  bleed 3mm"#,
    )
    .unwrap();
    run(root, ["build"], true);
    let doc = lopdf::Document::load(root.join("build/pass.pdf")).unwrap();
    let page = doc.get_dictionary(doc.get_pages()[&1]).unwrap();
    let bounds = |name: &[u8]| {
        page.get(name)
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_float_f64().unwrap())
            .collect::<Vec<_>>()
    };
    let media = bounds(b"MediaBox");
    let bleed = bounds(b"BleedBox");
    assert!(
        media[0] <= bleed[0]
            && media[1] <= bleed[1]
            && media[2] >= bleed[2]
            && media[3] >= bleed[3]
    );
}

#[test]
fn native_and_exchange_files_can_share_one_design() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("card.pf"), CARD).unwrap();
    let pm = r#"entry Job "card.pf"
profile demo "demo.icc"
export native from Job.cards
export exchange from Job.cards
  take all
  format x4 demo
  map cut layer "Outline" spot "Knife""#;
    fs::write(root.join("Printarium.pm"), pm).unwrap();
    run(root, ["build"], false);
    let profile = fixtures::exchange_profile();
    fs::write(root.join("demo.icc"), &profile).unwrap();
    let out = run(root, ["build"], true);
    assert_eq!(
        out["files"][1]["profile_sha256"],
        format!("{:x}", Sha256::digest(&profile))
    );
    let native = lopdf::Document::load(root.join("build/native.pdf")).unwrap();
    assert!(!native.catalog().unwrap().has(b"OutputIntents"));
    let x = root.join("build/exchange.pdf");
    let prior = fs::read(&x).unwrap();
    let pdf = lopdf::Document::load_mem(&prior).unwrap();
    assert!(pdf.catalog().unwrap().has(b"OutputIntents"));
    assert!(pdf.catalog().unwrap().has(b"OCProperties"));
    assert_eq!(
        out["files"][1]["pages"][0]["bindings"][0]["layer"],
        "Outline"
    );
    let preview = run(
        root,
        [
            "build", "--export", "exchange", "--view", "proof", "--out", "proof",
        ],
        true,
    );
    assert_eq!(preview["files"][0]["source"], "exchange.pdf");
    assert_eq!(
        preview["views"][0]["data"]["sha256"],
        out["files"][1]["sha256"]
    );
    assert!(
        image::open(root.join("proof/exchange-001.png"))
            .unwrap()
            .width()
            > 100
    );
    fs::write(
        root.join("demo.icc"),
        fixtures::narrow_rgb().encode().unwrap(),
    )
    .unwrap();
    run(root, ["build"], false);
    assert_eq!(fs::read(x).unwrap(), prior);
}

#[test]
fn typst_resources_use_the_source_path_and_do_not_reserve_a_pdf_name() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let pm = root.join("Printarium.pm");
    let base = r#"entry A "card.pf"
typst "type/text.typ"
  inputs ["type/words.typ"]"#;
    let card = CARD.replace(
        "front = [dot]",
        r#"front = [art.pages("type/text.typ")[1].layer]"#,
    );
    fs::write(root.join("card.pf"), card).unwrap();
    for invalid in [
        "command \"typst\"",
        "fonts [\"../hidden.ttf\"]",
        "fonts [\"hidden.txt\"]",
        "fonts [\"font.ttf\",\"FONT.ttf\"]",
        "inputs [\"../secret\"]",
        "inputs [\"type/text.typ\"]",
    ] {
        fs::write(&pm, base.replace("inputs [\"type/words.typ\"]", invalid)).unwrap();
        run(root, ["check"], false);
    }
    fs::write(&pm, base).unwrap();
    run(root, ["check"], true);
    run(root, ["build"], false);
    assert!(!root.join("build").exists());
    fs::create_dir(root.join("type")).unwrap();
    fs::write(
        root.join("type/text.typ"),
        r#"#import "words.typ": word
#set page(width: 30mm, height: 20mm, margin: 2mm, fill: none)
#set text(fill: cmyk(0%,0%,0%,100%))
First
#pagebreak()
#word"#,
    )
    .unwrap();
    fs::write(root.join("type/words.typ"), r#"#let word = "Second""#).unwrap();
    run(root, ["build"], cfg!(feature = "typeset"));
    let pdf = root.join("type/text.pdf");
    assert!(!pdf.exists());
    fs::write(&pm, base.replace("\"type/words.typ\"", "")).unwrap();
    run(root, ["build"], false);
    fs::write(&pm, base).unwrap();
    fs::write(&pdf, b"handmade").unwrap();
    run(root, ["check"], true);
    run(root, ["build"], cfg!(feature = "typeset"));
    assert_eq!(fs::read(&pdf).unwrap(), b"handmade");
    fs::write(
        root.join("card.pf"),
        CARD.replace(
            "front = [dot]",
            r#"front = [art.pages("type/text.pdf")[0].layer]"#,
        ),
    )
    .unwrap();
    run(root, ["build"], false);
    fs::write(&pm, format!("{base}\ntypst \"type/text.typ\"\n  fonts []")).unwrap();
    run(root, ["check"], false);
}

#[test]
fn direct_document_needs_no_manifest_and_retains_native_page_boxes() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let input = root.join("book.pf");
    fs::write(&input, r#"emit book = art.pages("book.typ")"#).unwrap();
    fs::write(
        root.join("book.typ"),
        r#"#set page(width:148mm, height:210mm, margin:8mm, bleed:3mm)
#outline()
#pagebreak()
= Chapter
Second"#,
    )
    .unwrap();
    run(root, ["check", "book.pf"], true);

    let result = run(root, ["build", "book.pf"], cfg!(feature = "typeset"));
    if cfg!(feature = "typeset") {
        let pages = &result["files"][0]["pages"];
        assert_eq!(pages.as_array().unwrap().len(), 2);
        assert_eq!(pages[1]["placements"][0]["source_page"], 2);
        let path = root
            .join("build")
            .join(result["files"][0]["path"].as_str().unwrap());
        let pdf = lopdf::Document::load(path).unwrap();
        assert_eq!(pdf.get_pages().len(), 2);
        assert!(
            !pdf.get_dictionary(pdf.get_pages()[&1])
                .unwrap()
                .has(b"Annots")
        );
    }
    let mut doc = lopdf::Document::with_version("1.7");
    let tree = doc.new_object_id();
    use lopdf::dictionary;
    let page = doc.add_object(dictionary! {
        "Type"=>"Page", "Parent"=>tree, "Rotate"=>90,
        "MediaBox"=>vec![0.into(),0.into(),200.into(),200.into()],
        "CropBox"=>vec![10.into(),20.into(),154.into(),128.into()],
        "TrimBox"=>vec![46.into(),38.into(),118.into(),110.into()],
        "BleedBox"=>vec![28.into(),29.into(),136.into(),119.into()]
    });
    doc.set_object(
        tree,
        dictionary! {"Type"=>"Pages","Kids"=>vec![page.into()],"Count"=>1},
    );
    let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>tree});
    doc.trailer.set("Root", catalog);
    doc.save(root.join("book.pdf")).unwrap();
    fs::write(&input, r#"emit book = art.pages("book.pdf")"#).unwrap();
    let output = run(root, ["build", "book.pf", "--out", "boxes"], true);
    let pdf = lopdf::Document::load(
        root.join("boxes")
            .join(output["files"][0]["path"].as_str().unwrap()),
    )
    .unwrap();
    let page = pdf.get_dictionary(pdf.get_pages()[&1]).unwrap();
    for (name, expected) in [
        ("MediaBox", [0., 0., 108., 144.]),
        ("TrimBox", [18., 36., 90., 108.]),
        ("BleedBox", [9., 18., 99., 126.]),
    ] {
        let rect = page.get(name.as_bytes()).unwrap().as_array().unwrap();
        assert_eq!(rect.len(), 4);
        for (v, pt) in rect.iter().zip(expected) {
            assert!(
                (v.as_float_f64().unwrap() - pt).abs() < 0.002,
                "{name}: {rect:?}"
            );
        }
    }
}
