//! Check export conditions against the delivered PDF or the requested calibrated view.
mod cli_result;
#[path = "../src/icc/fixtures.rs"]
mod fixtures;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

fn build(root: &Path, file: Option<&Path>, view: Option<&str>, ok: bool) -> Value {
    let mut args: Vec<&OsStr> = vec!["build".as_ref()];
    let mut dir = root;
    if root.join("output.icc").is_file() {
        if let Some(file) = file {
            let stem = file.file_stem().unwrap().to_str().unwrap();
            if file.is_relative() {
                fs::copy(file, root.join(file.file_name().unwrap())).unwrap();
                fs::copy("tests/fixtures/geometry.pf", root.join("geometry.pf")).unwrap();
            }
            fs::write(root.join("Printarium.pm"),format!("entry Doc \"{stem}.pf\"\nprofile synthetic \"output.icc\"\nexport art from Doc.{stem}\n  format x4 synthetic")).unwrap();
        }
        if view == Some("softproof") {
            args.push("--profile".as_ref());
            args.push("synthetic".as_ref());
        }
    } else if let Some(file) = file {
        dir = Path::new(".");
        args.push(file.as_os_str());
    }
    if let Some(view) = view {
        args.push("--view".as_ref());
        args.push(view.as_ref());
    }
    let output = root.join(view.unwrap_or("print"));
    args.push("--out".as_ref());
    args.push(output.as_os_str());
    cli_result::run(dir, args, ok)
}
fn write(root: &Path, profile: &[u8]) {
    fs::write(root.join("output.icc"), profile).unwrap();
}

fn files<'a>(report: &'a Value, role: &'a str) -> impl Iterator<Item = &'a Value> {
    report["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter(move |file| file["role"] == role)
}
fn print(root: &Path, report: &Value) -> PathBuf {
    root.join("print").join(
        files(report, "art").next().unwrap()["path"]
            .as_str()
            .unwrap(),
    )
}

#[test]
fn calibrated_softproof_is_profile_specific_and_cannot_replace_print() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let sample = Some(Path::new("tests/fixtures/recursion.pf"));
    let preview = |ok| build(root, sample, Some("softproof"), ok);
    let read = |side: &Value| {
        let png = fs::read(root.join("softproof").join(side["file"].as_str().unwrap())).unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(&png))
            .read_info()
            .unwrap();
        assert!(decoder.info().srgb.is_some());
        image::load_from_memory(&png)
            .unwrap()
            .into_rgba8()
            .get_pixel(210, 210)
            .0
    };

    preview(false);
    let first = fixtures::narrow_rgb().encode().unwrap();
    write(root, &first);
    let a = &preview(true)["views"][0]["data"];
    assert_eq!(a["space"], "RGB");
    let side = &a["sides"][0];
    assert!(side["changed_pixels_over_one_code"].as_u64().unwrap() > 0);
    let rgb = read(side);
    assert_ne!(rgb, [223, 108, 49, 255]);
    build(root, sample, None, false);
    assert!(!root.join("print").exists());

    let second = fixtures::black_only_cmyk().encode().unwrap();
    fs::write(root.join("output.icc"), b"damaged").unwrap();
    preview(false);
    assert_eq!(read(side), rgb);
    write(root, &second);
    let b = &preview(true)["views"][0]["data"];
    assert_eq!(b["space"], "CMYK");
    assert_ne!(a["destination_sha256"], b["destination_sha256"]);
    let cmyk = read(&b["sides"][0]);
    assert!(
        cmyk[0].abs_diff(cmyk[1]) < 4 && cmyk[1].abs_diff(cmyk[2]) < 4,
        "{cmyk:?}"
    );
    assert_ne!(rgb, cmyk);
    build(
        root,
        Some(Path::new("tests/fixtures/swatches.pf")),
        Some("softproof"),
        false,
    );
    assert_eq!(read(&b["sides"][0]), cmyk);
}

#[test]
fn unbound_print_separates_the_mask_and_leaves_the_destination_open() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let sample = Some(Path::new("tests/fixtures/swatches.pf"));
    let proof = build(root, sample, Some("proof"), true);
    assert_eq!(proof["views"][0]["data"]["sides"][0]["clipped"], true);
    let report = build(root, sample, None, true);
    assert_eq!(files(&report, "marks").count(), 1);
    assert_eq!(files(&report, "art").count(), 1);
    let page = &files(&report, "art").next().unwrap()["pages"][0];
    let tac = &page["source_tac"];
    assert_eq!(tac["limit_percent"], Value::Null);
    assert_eq!(tac["above"], Value::Null);
    assert_eq!(tac["measured"], 9);
    assert_eq!(tac["count"], 10);
    assert_eq!(tac["peak_mm"], json!([30., 30.]));
    assert_eq!(tac["peak_percent"], 210.);
    for file in report["files"].as_array().unwrap() {
        let path = root.join("print").join(file["path"].as_str().unwrap());
        let doc = lopdf::Document::load(path).unwrap();
        assert!(!doc.catalog().unwrap().has(b"OutputIntents"));
    }
}

#[test]
fn reports_tac_and_preserves_the_previous_files_on_profile_failure() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let card = root.join("spot.pf");
    fs::write(
        &card,
        r#"face=paper.flat((10mm,10mm))
ink=color.tint([(color.ink("Cyan"),0.8),(color.ink("Magenta"),0.3),(color.ink("Black"),1.0)])
emit [part(face,front = [draw.fill(face.region,ink)])]"#,
    )
    .unwrap();
    let data = fixtures::exchange_profile();
    write(root, &data);
    let report = build(root, Some(&card), None, true);
    let path = print(root, &report);
    let pdf = fs::read(&path).unwrap();
    printarium::output_intent::inspect(&pdf, &data).unwrap();
    let tac = &files(&report, "art").next().unwrap()["pages"][0]["source_tac"];
    assert_eq!(tac["peak_percent"], 210.);
    assert_eq!(tac["above"], Value::Null);
    assert_eq!(
        report["files"][0]["profile_sha256"],
        format!("{:x}", Sha256::digest(&data))
    );
    fs::write(root.join("output.icc"), b"damaged").unwrap();
    build(root, Some(&card), None, false);
    assert_eq!(fs::read(path).unwrap(), pdf);
}

#[test]
fn pdfx4_describes_the_complete_paired_document_and_keeps_its_inks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let card = root.join("edition.pf");
    fs::write(
        &card,
        r##"area = paper.flat((30mm, 20mm))
lake = color.ink("Lake Blue", color.rgb("#336699"))
wash = draw.fill(area.region, color.tint([(lake, 0.5)]))
over = draw.fill(area.region, color.tint([(color.ink("Black"), 0.8)]), overprint = true)
emit [part(area, front = [wash, over], reverse = [wash])]"##,
    )
    .unwrap();
    let profile = fixtures::exchange_profile();
    write(root, &profile);
    let report = build(root, Some(&card), None, true);
    let path = print(root, &report);
    let pdf = fs::read(&path).unwrap();
    printarium::output_intent::inspect(&pdf, &profile).unwrap();
    let doc = lopdf::Document::load_mem(&pdf).unwrap();
    assert_eq!(doc.version, "1.6");
    assert_eq!(doc.get_pages().len(), 2);
    let ids = doc.trailer.get(b"ID").unwrap().as_array().unwrap();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0].as_str().unwrap().len(), 16);
    assert_eq!(ids[0], ids[1]);
    let root_dict = doc.catalog().unwrap();
    let intents = root_dict.get(b"OutputIntents").unwrap().as_array().unwrap();
    assert_eq!(intents.len(), 1);
    let target = doc
        .get_dictionary(intents[0].as_reference().unwrap())
        .unwrap();
    let condition =
        lopdf::decode_text_string(target.get(b"OutputConditionIdentifier").unwrap()).unwrap();
    assert_eq!(condition, "Synthetic CMYK");
    let info = lopdf::decode_text_string(target.get(b"Info").unwrap()).unwrap();
    assert!(info.contains(&format!("{:x}", Sha256::digest(&profile))));
    let xmp = root_dict
        .get_deref(b"Metadata", &doc)
        .unwrap()
        .as_stream()
        .unwrap();
    assert!(!xmp.dict.has(b"Filter"));
    let xml = roxmltree::Document::parse(std::str::from_utf8(&xmp.content).unwrap()).unwrap();
    let rdf = xml
        .descendants()
        .find(|n| n.has_tag_name("Description"))
        .unwrap();
    assert_eq!(
        rdf.attribute(("http://www.npes.org/pdfx/ns/id/", "GTS_PDFXVersion")),
        Some("PDF/X-4")
    );
    assert_eq!(
        rdf.attribute(("http://ns.adobe.com/pdf/1.3/", "Trapped")),
        Some("False")
    );
    for field in ["CreateDate", "ModifyDate", "MetadataDate"] {
        assert!(
            rdf.attribute(("http://ns.adobe.com/xap/1.0/", field))
                .is_some()
        );
    }
    let mm = "http://ns.adobe.com/xap/1.0/mm/";
    assert_eq!(rdf.attribute((mm, "VersionID")), Some("1"));
    assert_eq!(rdf.attribute((mm, "RenditionClass")), Some("default"));
    let uuid = rdf
        .attribute((mm, "DocumentID"))
        .unwrap()
        .strip_prefix("uuid:")
        .unwrap()
        .replace('-', "");
    let hex = ids[0]
        .as_str()
        .unwrap()
        .iter()
        .map(|n| format!("{n:02x}"))
        .collect::<String>();
    assert_eq!(uuid, hex);
    let info = doc
        .trailer
        .get_deref(b"Info", &doc)
        .unwrap()
        .as_dict()
        .unwrap();
    assert_eq!(info.get(b"Trapped").unwrap().as_name().unwrap(), b"False");
    assert_eq!(
        info.get(b"GTS_PDFXVersion").unwrap().as_str().unwrap(),
        b"PDF/X-4"
    );
    assert!(!info.has(b"GTS_PDFXConformance"));
    assert!(pdf.windows(b"/DeviceN".len()).any(|b| b == b"/DeviceN"));
    assert!(
        pdf.windows(b"Lake#20Blue".len())
            .any(|b| b == b"Lake#20Blue")
    );
    let mut too_new = profile.clone();
    too_new[9] = 0x40;
    write(root, &too_new);
    build(root, Some(&card), None, false);
    fs::write(root.join("output.icc"), b"").unwrap();
    let failed = build(root, Some(&card), None, false);
    assert!(
        failed["diagnostics"]
            .to_string()
            .to_lowercase()
            .contains("icc")
    );
    assert_eq!(fs::read(path).unwrap(), pdf);
}

#[cfg(feature = "typeset")]
#[test]
fn typeset_candidate_embeds_the_bound_profile_in_every_printed_part() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let profile = fixtures::exchange_profile();
    write(root, &profile);
    fs::create_dir(root.join("carton")).unwrap();
    for path in [
        "geometry.pf",
        "carton/flat.pf",
        "carton/ornament.pf",
        "carton/title.typ",
        "carton/pine.svg",
    ] {
        fs::copy(Path::new("tests/fixtures").join(path), root.join(path)).unwrap();
    }
    fs::write(
        root.join("Printarium.pm"),
        r#"entry carton "carton/flat.pf"
profile synthetic "output.icc"
export art from carton.flat
  files item
  format x4 synthetic"#,
    )
    .unwrap();
    let report = build(root, None, None, true);
    assert_eq!(files(&report, "art").count(), 2);
    for file in files(&report, "art") {
        let pdf = fs::read(root.join("print").join(file["path"].as_str().unwrap())).unwrap();
        printarium::output_intent::inspect(&pdf, &profile).unwrap();
    }
}

#[test]
fn reports_raster_resolution_and_rejects_rgb_exchange_without_replacing_art() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let card = root.join("card.pf");
    image::RgbImage::new(10, 10)
        .save(root.join("photo.png"))
        .unwrap();
    fs::write(
        &card,
        r#"image=art.raster("photo.png",size = (25.4mm,25.4mm))
emit [part(paper.flat((25.4mm,25.4mm)),front = [image.layer])]"#,
    )
    .unwrap();
    let report = build(root, Some(&card), None, true);
    let path = print(root, &report);
    let original = fs::read(&path).unwrap();
    let rasters = &files(&report, "art").next().unwrap()["pages"][0]["rasters"];
    assert_eq!(rasters.as_array().unwrap().len(), 1);
    write(root, &fixtures::exchange_profile());
    let failed = build(root, Some(&card), None, false);
    assert!(failed["diagnostics"].to_string().contains("DeviceRGB"));
    assert_eq!(fs::read(path).unwrap(), original);
}
