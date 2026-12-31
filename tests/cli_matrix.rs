//! Cross-product tests for selective PDF encoding, masks, frames and records.
mod cli_result;
use serde_json::{Value, json};
use std::{fs, path::Path};

fn run(dir: &Path, args: &[&str], ok: bool) -> Value {
    cli_result::run(dir, ["build"].into_iter().chain(args.iter().copied()), ok)
}

fn project(root: &Path, pf: &str, pm: &str) {
    fs::write(root.join("card.pf"), pf).unwrap();
    fs::write(
        root.join("Printarium.pm"),
        format!("entry A \"card.pf\"\n{pm}"),
    )
    .unwrap();
}

#[test]
fn variable_record_is_required_and_private() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let pf = r#"zone = rect(point(6mm, 6mm), size(20mm, 20mm))
qr = code.variable("id", zone, field = "key", format = code.qr())
emit card = [part(flat(size(32mm, 32mm)), front = [qr])]"#;
    project(
        root,
        pf,
        "export card from A.card\nexport die from A.card\n  take cut",
    );
    let pending = run(root, &["--plan"], true);
    assert!(
        pending["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == "record" && c["status"] == "pending")
    );
    run(root, &[], false);
    run(root, &["--export", "die", "--out", "die"], true);
    run(
        root,
        &["--export", "card", "--view", "proof", "--plan"],
        false,
    );
    let mut last = String::new();
    for content in ["urn:sample:12345", "urn:sample:67432"] {
        fs::write(root.join("record.json"), json!({"key":content}).to_string()).unwrap();
        let result = run(root, &["--record", "record.json"], true);
        assert!(!result.to_string().contains(content));
        let f = &result["files"][0];
        assert_eq!(f["path"], "card.pdf");
        assert_ne!(last, f["sha256"]);
        last = f["sha256"].as_str().unwrap().to_string();
    }
    let old = fs::read(root.join("build/card.pdf")).unwrap();
    for invalid in [
        r#"{"key":"private","key":"b"}"#.to_string(),
        r#"{"key":"private"} {}"#.to_string(),
        format!(r#"{{"key":"private{}"}}"#, "X".repeat(65536)),
    ] {
        fs::write(root.join("record.json"), invalid).unwrap();
        let result = run(root, &["--record", "record.json"], false);
        assert!(!result.to_string().contains("private"));
        assert_eq!(fs::read(root.join("build/card.pdf")).unwrap(), old);
    }
}

#[test]
fn variable_frame_follows_the_cut_before_record_binding() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = r#"zone = rect(point(1mm, 1mm), size(20mm, 20mm))
stock = blank(disk(point(20mm, 20mm), 20mm))
emit disk = [part(stock, front = [code.variable("id", zone, "key", code.qr())])]"#;
    fs::write(root.join("disk.pf"), source).unwrap();
    let err = run(root, &["disk.pf", "--plan"], false);
    assert!(
        err["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("outside")
    );
    fs::write(
        root.join("disk.pf"),
        source.replace("(1mm, 1mm)", "(10mm, 10mm)"),
    )
    .unwrap();
    run(root, &["disk.pf", "--plan"], true);
}

const MARKS: &str = r#"dot = disk(point(4mm, 4mm), 1mm)
zone = rect(point(2mm, 2mm), size(8mm, 8mm))
sheet = part(
  flat(size(20mm, 20mm))
  front = [fill(dot, color.black())]
  reverse = [fill(dot, color.black())]
  marks = [
    mask("varnish", dot)
    coding("lot", zone, side.reverse())
  ]
)
emit cards = [sheet]"#;

#[test]
fn processing_steps_are_registered_to_their_source_side() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    project(
        root,
        MARKS,
        r#"export layered from A.cards
  take all
  map cut process "PlateMaking.Cutting" colorant "Black"
  map varnish layer "Gloss" spot "SpotUV"
export positions from A.cards
  take frames
export gloss from A.cards
  take varnish"#,
    );
    let result = run(root, &[], true);
    let pages = &result["files"][0]["pages"];
    assert_eq!(pages[0]["side"], "front");
    assert_eq!(pages[0]["bindings"][1]["ink"], "SpotUV");
    assert_eq!(pages[1]["side"], "reverse");
    assert_eq!(pages[1]["bindings"][0]["operation"]["field"], "lot");
    assert_eq!(result["files"][1]["pages"][0]["side"], "reverse");
    assert_eq!(
        result["files"][2]["pages"][0]["bindings"][0]["ink"],
        "varnish"
    );
    let doc = lopdf::Document::load(root.join("build/layered.pdf")).unwrap();
    let mut keys = vec![];
    for group in doc.objects.values().filter_map(|o| o.as_dict().ok()) {
        if let Ok(meta) = group.get(b"GTS_Metadata").and_then(lopdf::Object::as_dict) {
            let key = meta.get(b"GTS_ProcStepsGroup").unwrap().as_name().unwrap();
            if key == b"PlateMaking" {
                assert_eq!(
                    meta.get(b"GTS_ProcStepsColorant")
                        .unwrap()
                        .as_name()
                        .unwrap(),
                    b"Black"
                );
            }
            keys.push(String::from_utf8(key.to_vec()).unwrap());
        }
    }
    keys.sort();
    assert_eq!(keys, ["PlateMaking", "Positions", "Varnish"]);
}

#[test]
fn repeats_keep_individual_bindings_and_share_their_compatible_layer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = r#"rim = disk(point(5mm, 5mm), 4mm)
lot = rect(point(4mm, 4mm), size(2mm, 2mm))
label = tile(
  size(10mm, 10mm)
  front = [fill(rim, color.black())]
  marks = [trace("kisscut", contours(rim)), mask("white", rim), coding("lot",lot)]
)
carrier = part(
  flat(size(30mm, 20mm))
  placed = [place("a", label, point(1mm,2mm)), place("b", label, point(15mm,2mm))]
)
emit mixed = [carrier]"#;
    project(
        root,
        source,
        r#"export rings from A.mixed
  take paths kisscut
  map kisscut layer "Label cut" spot "KissCut"
export base from A.mixed
  take white
export positions from A.mixed
  take frames"#,
    );
    let result = run(root, &[], true);
    let file = &result["files"][0];
    let page = &file["pages"][0];
    assert_eq!(page["tiles"][1]["origin_mm"], json!([15., 2.]));
    let bindings = page["bindings"].as_array().unwrap();
    assert_eq!(bindings.len(), 3);
    assert_eq!(bindings[1]["layer"], "Label cut");
    assert_eq!(bindings[2]["layer"], "Label cut");
    assert_ne!(bindings[1]["step"], bindings[2]["step"]);
    let doc = lopdf::Document::load(root.join("build/rings.pdf")).unwrap();
    let keys = doc
        .objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .filter(|g| g.has(b"GTS_Metadata"))
        .count();
    assert_eq!(keys, 2);
    let base = &result["files"][1]["pages"][0]["bindings"];
    assert_eq!(base.as_array().unwrap().len(), 2);
    assert_eq!(base[0]["process"], "White");
    assert_eq!(base[1]["ink"], "White");
    let frames = &result["files"][2]["pages"][0]["bindings"];
    assert_eq!(frames[0]["step"], "a/lot");
    assert_eq!(frames[1]["step"], "b/lot");
    assert_ne!(
        frames[0]["operation"]["frame_mm"],
        frames[1]["operation"]["frame_mm"]
    );
}

#[test]
fn custom_masks_need_a_known_encoding_or_an_explicit_mask_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = MARKS.replace("varnish", "scratch");
    let pm = "export scratch from A.cards\n  take scratch";
    project(root, &source, pm);
    let error = run(root, &[], false);
    assert!(error["diagnostics"].to_string().contains("process"));
    project(
        root,
        &source,
        &format!("{pm}\n  map scratch process \"Varnish\""),
    );
    let mapped = run(root, &[], true);
    assert_eq!(
        mapped["files"][0]["pages"][0]["bindings"][0]["process"],
        "Varnish"
    );
    let mask = format!("{pm}\n  format mask-pdf");
    project(root, &source, &mask);
    let output = run(root, &[], true);
    assert_eq!(output["files"][0]["role"], "mask");
    let path = root.join("build/scratch.pdf");
    let prior = fs::read(&path).unwrap();
    let doc = lopdf::Document::load_mem(&prior).unwrap();
    assert!(!doc.catalog().unwrap().has(b"OCProperties"));
    let pair = source.replace(
        "mask(\"scratch\", dot)",
        "mask(\"scratch\", dot), mask(\"glue\", dot)",
    );
    project(root, &pair, &mask.replace("take scratch", "take masks"));
    let err = run(root, &[], false);
    assert!(err["diagnostics"].to_string().contains("one selected mask"));
    assert_eq!(fs::read(path).unwrap(), prior);
}

#[test]
fn mapped_finish_uses_intersection_contours_and_keeps_fractional_tint() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let area = "finish.solid(rect(point(1mm, 1mm), size(4mm, 4mm)))";
    let pair =
        format!("finish.intersect({area}, finish.solid(rect(point(2mm, 2mm), size(6mm, 6mm))))");
    let source = |expr: &str| {
        MARKS.replace(
            "mask(\"varnish\", dot)",
            &format!("finish.cover(\"glue\", {expr})"),
        )
    };
    let pm = "export glue from A.cards\n  take glue\n  map glue layer \"Tabs\" spot \"Adhesive\"";
    project(root, &source(&pair), pm);
    let f = &run(root, &[], true)["files"][0];
    assert_eq!(f["pages"][0]["bindings"][0]["ink"], "Adhesive");
    let commands = || {
        let doc = lopdf::Document::load(root.join("build/glue.pdf")).unwrap();
        String::from_utf8(doc.get_page_content(doc.get_pages()[&1])).unwrap()
    };
    let content = commands();
    assert!(!content.contains("W*"));
    assert!(content.contains("2.00000000 2.00000000 m"));
    assert!(content.contains("5.00000000 5.00000000 l"));
    assert!(!content.contains("8.00000000"));
    project(
        root,
        &source(&format!("finish.intersect({area}, finish.solid(dot))")),
        pm,
    );
    assert!(
        run(root, &[], false)["diagnostics"]
            .to_string()
            .contains("explicit contours")
    );
    let half = "finish.level(rect(point(1mm, 1mm), size(4mm, 4mm)), 0.5)";
    let union = |n| {
        (1..n).fold(half.to_string(), |a, _| {
            format!("finish.union({a}, {half})")
        })
    };
    project(root, &source(&union(2)), pm);
    run(root, &[], true);
    assert!(commands().contains("0.7500000000 scn"));
    project(root, &source(&union(13)), pm);
    assert!(
        run(root, &[], false)["diagnostics"]
            .to_string()
            .contains("12-region")
    );
    project(
        root,
        &source(&union(13)),
        "export glue from A.cards\n  take glue\n  format mask-pdf",
    );
    run(root, &[], true);
}
