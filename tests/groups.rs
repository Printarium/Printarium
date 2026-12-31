mod cli_result;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

const MIX: &str = r#"dot = fill(disk(point(3mm, 3mm), 1mm), color.black())
a = frame(size(10mm, 8mm), [dot])
b = frame(size(9mm, 7mm), [])
stock = flat(a.size)
one = instance("one", part(stock, front = [dot]))
two = instance("two", part(stock, front = [dot], reverse = [dot]))
emit body = [a, b, a]
emit cards = [one, two]"#;

fn build(dir: &Path, pm: &str, args: &[&str], ok: bool) -> Value {
    fs::write(dir.join("Printarium.pm"), format!("entry A \"m.pf\"\n{pm}")).unwrap();
    cli_result::run(dir, ["build"].into_iter().chain(args.iter().copied()), ok)
}

#[test]
fn page_map_follows_emits_local_trim_and_explicit_blanks() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    fs::write(root.join("m.pf"), MIX).unwrap();
    let pm = "export reader from A.body\nexport cards from A.cards";
    let plan = build(root, pm, &["--plan"], true);
    assert!(!root.join("build").exists());
    let output = build(root, pm, &[], true);
    let files = output["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    for (i, f) in files.iter().enumerate() {
        assert_eq!(plan["files"][i]["pages"], f["pages"]);
        let pdf =
            lopdf::Document::load(root.join("build").join(f["path"].as_str().unwrap())).unwrap();
        let pages = pdf.get_pages();
        assert_eq!(pages.len(), 3);
        for (n, id) in pages {
            let info = &f["pages"][n as usize - 1];
            assert_eq!(info["page"], n);
            let trim = pdf
                .get_dictionary(id)
                .unwrap()
                .get(b"TrimBox")
                .unwrap()
                .as_array()
                .unwrap();
            let width = (trim[2].as_float().unwrap() - trim[0].as_float().unwrap()) * 25.4 / 72.;
            assert!((f64::from(width) - info["trim_mm"][0].as_f64().unwrap()).abs() < 0.002);
        }
    }
    assert_eq!(files[0]["path"], "reader.pdf");
    assert!(files[0]["trim_mm"].is_null());
    assert_eq!(files[0]["pages"][1]["trim_mm"], json!([9., 7.]));
    let cards = &files[1]["pages"];
    for (i, (item, side)) in [(0, "front"), (1, "front"), (1, "reverse")]
        .iter()
        .enumerate()
    {
        assert_eq!(cards[i]["item"], *item);
        assert_eq!(cards[i]["side"], *side);
    }
    let split = build(root, "", &[], true);
    let files = split["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!(files[0]["path"], "body.pdf");
    assert_eq!(files[1]["path"], "cards/one.pdf");
    assert_eq!(files[2]["path"], "cards/two.pdf");
    assert_eq!(files[2]["pages"].as_array().unwrap().len(), 2);
}

#[test]
fn interleaved_exports_keep_each_payload_with_its_metadata_and_proof() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("m.pf"), MIX).unwrap();
    let pm = r#"entry B "m.pf"
export cuts from A.cards
  take cut
  files item
export reader from B.body
export fronts from A.cards
  files item"#;
    let plan = build(root, pm, &["--plan"], true);
    assert!(!root.join("build").exists());
    let report = build(root, pm, &[], true);
    let expected = [
        ("A", "cuts/one.pdf"),
        ("A", "cuts/two.pdf"),
        ("B", "reader.pdf"),
        ("A", "fronts/one.pdf"),
        ("A", "fronts/two.pdf"),
    ];
    let files = report["files"].as_array().unwrap();
    assert_eq!(files.len(), expected.len());
    assert_eq!(plan["files"].as_array().unwrap().len(), expected.len());
    for (i, (entry, path)) in expected.into_iter().enumerate() {
        let f = &files[i];
        assert_eq!(f["entry"], entry);
        assert_eq!(f["path"], path);
        assert_eq!(plan["files"][i]["path"], path);
        assert_eq!(plan["files"][i]["pages"], f["pages"]);
        let bytes = fs::read(root.join("build").join(path)).unwrap();
        assert_eq!(f["sha256"], format!("{:x}", Sha256::digest(&bytes)));
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        assert_eq!(pdf.get_pages().len(), f["pages"].as_array().unwrap().len());
    }
    let proof = build(
        root,
        pm,
        &["--export", "fronts", "--view", "proof", "--out", "preview"],
        true,
    );
    let images = proof["files"].as_array().unwrap();
    assert_eq!(images.len(), 3);
    for (i, (source, page)) in [(0, 1), (1, 1), (1, 2)].into_iter().enumerate() {
        let pdf = &files[3 + source];
        assert_eq!(proof["views"][source]["data"]["sha256"], pdf["sha256"]);
        assert_eq!(images[i]["source"], pdf["path"]);
        assert_eq!(images[i]["source_page"], page);
        let filename = images[i]["path"].as_str().unwrap();
        let image = image::open(root.join("preview").join(filename)).unwrap();
        assert!(image.width() > image.height());
    }
}

#[test]
fn selectors_are_unions_and_do_not_move_items_between_slots() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = MIX.replace(
        "reverse = [dot]",
        "reverse = [dot], marks = [mask(\"glue\", disk(point(3mm, 3mm), 1mm))]",
    );
    fs::write(root.join("m.pf"), source).unwrap();
    let pm = r#"export paste from A.cards
  take masks glue
  map glue layer "Back tab" spot "Adhesive"
export cut from A.cards
  take paths
  files item
export press from A.cards
  take all glue
  part two"#;
    let out = build(root, pm, &[], true);
    let files = out["files"].as_array().unwrap();
    assert_eq!(files.len(), 4);
    assert_eq!(files[0]["role"], "marks");
    assert_eq!(files[0]["pages"][0]["part"], "two");
    assert_eq!(files[0]["pages"][0]["item"], 1);
    assert_eq!(
        files[0]["pages"][0]["bindings"].as_array().unwrap().len(),
        1
    );
    assert_eq!(files[0]["pages"][0]["bindings"][0]["ink"], "Adhesive");
    assert_eq!(files[1]["path"], "cut/one.pdf");
    assert_eq!(files[2]["path"], "cut/two.pdf");
    assert_eq!(files[3]["role"], "layered");
    assert_eq!(
        files[3]["pages"][0]["bindings"].as_array().unwrap().len(),
        2
    );
    let last = fs::read(root.join("build/press.pdf")).unwrap();
    for (invalid, message) in [
        ("  part none", "unknown part"),
        ("  take glue\n  part one", "matched no mark"),
        ("  take art gule", "matched no mark"),
        ("  take frames", "no content"),
        ("  take art\n  map cut spot \"X\"", "matched no selected"),
        (
            "  take glue\n  map glue process \"Structural.Cutting\"",
            "geometry",
        ),
        ("  take cut\n  map cut spot \"Black\"", "reserved"),
        (
            "  take all\n  map cut spot \"Same\"\n  map glue spot \"Same\"",
            "conflicting",
        ),
        ("  take all\n  map cut layer \"Artwork\"", "reserved"),
    ] {
        let r = build(
            root,
            &format!("export press from A.cards\n{invalid}"),
            &[],
            false,
        );
        assert!(
            r["diagnostics"][0]["message"]
                .as_str()
                .unwrap()
                .contains(message),
            "{invalid}: {r}"
        );
        assert_eq!(fs::read(root.join("build/press.pdf")).unwrap(), last);
    }
}

#[test]
fn names_and_owner_protect_a_previous_build() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    fs::write(root.join("m.pf"), MIX).unwrap();
    let pm = "export cards from A.cards\nexport other from A.body";
    build(root, pm, &[], true);
    let old = fs::read(root.join("build/cards.pdf")).unwrap();
    build(root, &pm.replace("other", "CARDS"), &[], false);
    build(root, &pm.replace("other", "CON"), &[], false);
    assert_eq!(fs::read(root.join("build/cards.pdf")).unwrap(), old);
    let first = build(root, pm, &["--out", "book.zip"], true);
    assert_eq!(first["files"].as_array().unwrap().len(), 2);
    build(root, pm, &["--export", "cards", "--out", "book.zip"], false);
    let mut archive = zip::ZipArchive::new(fs::File::open(root.join("book.zip")).unwrap()).unwrap();
    let mut data = vec![];
    std::io::Read::read_to_end(&mut archive.by_name("cards.pdf").unwrap(), &mut data).unwrap();
    assert_eq!(data, old);
}

#[test]
fn item_names_are_single_portable_components() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let pm = "export \"样张_A\" from A.cards\n  files item";
    let pf = root.join("m.pf");
    fs::write(&pf, MIX.replace("\"one\"", "\"蓝_1\"")).unwrap();
    let result = build(root, pm, &[], true);
    assert_eq!(result["files"][0]["path"], "样张_A/蓝_1.pdf");
    for invalid in ["../outside", "a/b", "NUL", "two.", "TWO"] {
        fs::write(&pf, MIX.replace("\"one\"", &format!("\"{invalid}\""))).unwrap();
        build(root, pm, &[], false);
        assert!(!root.join("outside.pdf").exists());
    }
    assert!(root.join("build/样张_A/蓝_1.pdf").is_file());
}

#[test]
fn model_export_requires_a_whole_material_group() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("m.pf"), MIX.replace("[one, two]", "[one]")).unwrap();
    let pm = "export mockup from A.cards\n  format glb";
    let out = build(root, pm, &[], true);
    assert_eq!(out["files"][0]["role"], "model");
    let bytes = fs::read(root.join("build/mockup.glb")).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(
        u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize,
        bytes.len()
    );
    build(root, &pm.replace("A.cards", "A.body"), &[], false);
}
