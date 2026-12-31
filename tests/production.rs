mod cli_result;
use printarium::{
    diagnostic::Diagnostic,
    eval,
    ir::{Design, Side},
    loader,
};
use serde_json::to_value;
use std::{fs, path::Path};

const CODING: &str = include_str!("fixtures/coding.pf");

fn evaluate(source: &str) -> Result<Design, Diagnostic> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let entry = root.join("coding.pf");
    let overlay = [(entry.clone(), source.to_owned())].into_iter().collect();
    eval::evaluate(&loader::load_with(&entry, Some(&root), &overlay)?)
}

fn emit(parts: &str) -> Result<Design, Diagnostic> {
    let (defs, _) = CODING.split_once("emit [ready]").unwrap();
    evaluate(&format!("{defs}emit [{parts}]"))
}

#[test]
fn anonymous_copies_bind_their_own_steps_and_checks() {
    let design = emit("ready, ready").unwrap();
    assert_eq!(design.len(), 2);
    for part in design {
        let plan = part.plan(Side::Front);
        assert_eq!(plan.steps[0].id.as_deref(), Some("sun-gloss"));
        assert_eq!(plan.steps[1].after, ["sun-gloss"]);
        let task = to_value(&plan.steps[1]).unwrap();
        assert_eq!(task["kind"], "place");
        assert_eq!(task["field"], "item_uri");
        assert_eq!(plan.checks.len(), 2);
        for check in &plan.checks {
            assert_eq!(check.before.as_deref(), Some("serial"));
            assert_eq!(check.bounds_mm, [(79., 20.), (101., 42.)]);
            assert_eq!(to_value(check).unwrap()["status"], "passed");
        }
    }
}

#[test]
fn added_ink_violates_the_original_rule_at_its_declaration() {
    let dot = "paper.disk((90mm, 31mm), 2mm)";
    let err = emit(&format!(
        "paper.add(ready, front = [draw.fill({dot}, color.black())])"
    ))
    .unwrap_err();
    assert!(err.message.contains("no_ink failed on front before serial"));
    let line = CODING.lines().nth(err.start.line - 1).unwrap();
    assert!(line.contains("rule.no_ink"));
}

#[test]
fn reverse_code_allows_and_requires_solid_white() {
    let source = r#"blank = paper.flat((120mm, 60mm))
back = paper.opposite(blank, paper.rect((80mm, 21mm), (20mm, 20mm)))
white = color.ink("Opaque White", color.lab(100.0,0.0,0.0))
lot = code.later("lot", back, "batch", code.qr(), side = side.reverse())
emit [part(blank, reverse = [draw.fill(back, color.tint([(white, 1.0)]))],

marks = [lot], checks = [
        rule.no_ink(back, before = lot, except = [white]),
        rule.solid_ink(back, white, before = lot),
    ])]"#;
    let design = evaluate(source).unwrap();
    let checks = &design[0].plan(Side::Reverse).checks;
    assert_eq!(checks.len(), 2);
    for c in checks {
        assert_eq!(c.bounds_mm, [(20., 21.), (40., 41.)]);
        assert_eq!(to_value(c).unwrap()["status"], "passed");
    }
}

#[test]
fn overlapping_varnish_must_explicitly_follow_the_code() {
    let source = CODING.replace("varnish(sun,", "varnish(zone,");
    let prior = "step.after(serial, gloss), gloss";
    for steps in ["serial, gloss", "gloss, serial", prior] {
        let err = evaluate(&source.replace(prior, steps)).unwrap_err();
        let expected = "no_varnish failed on front before serial";
        assert!(err.message.contains(expected), "{steps}: {err}");
    }
    let ok = evaluate(&source.replace(prior, "step.after(gloss, serial), serial")).unwrap();
    let varnish = &ok[0].plan(Side::Front).checks[1];
    assert_eq!(to_value(varnish).unwrap()["status"], "passed");
}

#[test]
fn invalid_step_bindings_are_rejected_at_emit() {
    for (steps, message) in [
        ("step.after(serial, gloss)", "unknown step sun-gloss"),
        ("step.after(serial, finish.varnish(zone))", "requires an id"),
        ("serial, serial", "duplicate step or code id serial"),
        (
            "step.after(serial, gloss), step.after(gloss, serial)",
            "cyclic step order",
        ),
        (
            r#"step.after(gloss, code.later("serial", zone, "other", code.qr())), serial"#,
            "step serial has a different",
        ),
    ] {
        let err = emit(&format!("paper.add(base, marks = [{steps}])")).unwrap_err();
        assert!(err.message.contains(message), "{steps}: {err}");
    }
    let err =
        emit(r#"paper.add(ready, front = [code.variable("serial", zone, "lot", code.qr())])"#)
            .unwrap_err();
    assert!(err.message.contains("duplicate step or code id serial"));
}

#[test]
fn plates_bind_a_record_and_preserve_the_last_build_without_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let card = r#"zone = paper.rect((1mm, 1mm), (20mm, 20mm))
emit [part(paper.flat((22mm, 22mm)),

front = [code.variable("serial", zone, "lot", code.qr())])]"#;
    fs::write(root.join("card.pf"), card).unwrap();
    fs::write(root.join("record.json"), r#"{"lot":"LOT-7"}"#).unwrap();
    let build = |extra: &[&str], ok| {
        let args = ["build", "card.pf", "--view", "plates", "--out", "out"];
        cli_result::run(root, args.into_iter().chain(extra.iter().copied()), ok)
    };
    let data = build(&["--record", "record.json"], true);
    let report = &data["views"][0]["data"];
    assert!(fs::read_dir(root.join("out")).unwrap().all(|item| {
        let path = item.unwrap().path();
        matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("pdf" | "png")
        )
    }));
    let symbol = &report["sides"][0]["variables"][0];
    assert_eq!(symbol["id"], "serial");
    assert_eq!(symbol["field"], "lot");
    assert_eq!(symbol["modules"], 21);
    assert!(!report.to_string().contains("LOT-7"));
    let plate = &report["sides"][0]["plates"][0];
    assert_eq!(plate["name"], "Black");
    let png = root.join("out").join(plate["png"].as_str().unwrap());
    let bytes = fs::read(&png).unwrap();
    let gray = image::load_from_memory(&bytes).unwrap().into_luma8();
    assert_eq!(gray.dimensions(), (220, 220));
    // Version 1 QR, sampled across the quiet zone and top-left finder.
    let samples = [20, 41, 48, 62].map(|x| gray.get_pixel(x, 62)[0]);
    assert_eq!(samples, [255, 0, 255, 0]);
    let failure = build(&[], false);
    assert!(failure["diagnostics"].to_string().contains("--record"));
    assert_eq!(fs::read(png).unwrap(), bytes);
}

#[test]
fn knockout_clears_this_impression_only() {
    let source=CODING
        .replace("emit [ready]",r#"clear = paper.add(ready,front = [draw.fill(paper.disk((90mm,31mm),2mm),color.black()),draw.knockout(guard)])
emit [clear]"#);
    let design = evaluate(&source).unwrap();
    assert_eq!(
        to_value(&design[0].plan(Side::Front).checks[0]).unwrap()["status"],
        "passed"
    );
    let undercoat=source.replace("emit [clear]",r#"emit [paper.add(clear,marks = [finish.ink(color.ink("Base", color.lab(100.0,0.0,0.0)),finish.solid(zone),under = true)])]"#);
    assert!(
        evaluate(&undercoat)
            .unwrap_err()
            .message
            .contains("no_ink failed")
    );
}

#[test]
fn rotation_uses_the_whole_code_frame_and_keeps_the_center() {
    let source = CODING.replace("(80mm, 21mm), (20mm, 20mm)", "(100mm, 21mm), (20mm, 20mm)");
    evaluate(&source).unwrap();
    let tilted = source.replace("format = code.qr()", "format = code.qr(), angle = 45deg");
    assert!(
        evaluate(&tilted)
            .unwrap_err()
            .message
            .contains("blank bounds")
    );
    assert!(
        emit("paper.add(base,checks = [rule.no_ink(zone+zone)])")
            .unwrap_err()
            .message
            .contains("invalid check region")
    );
}

fn delivery(root: &Path, layers: &str, marks: &str, ok: bool) -> serde_json::Value {
    let card = format!(
        r#"sheet = paper.flat((30mm,20mm))
ground = draw.fill(sheet.region, color.black())
manual = draw.fill(paper.rect((-4mm,-4mm),(38mm,28mm)),color.black())
left = draw.path((0mm,0mm),[draw.line((0mm,20mm))])
top = draw.path((0mm,20mm),[draw.line((30mm,20mm))])
emit [part(sheet,front = [{layers}])]"#
    );
    fs::write(root.join("card.pf"), card).unwrap();
    fs::write(
        root.join("marks.pm"),
        format!("entry Doc \"card.pf\"\nexport card from Doc.card\n  {marks}"),
    )
    .unwrap();
    cli_result::run(root, ["build", "marks.pm"], ok)
}

#[test]
fn measured_bleed_preserves_manual_overhang_and_trim() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for (layer, mm) in [
        ("draw.bleed(ground)", 3.),
        ("manual", 4.),
        ("draw.bleed(manual)", 4.),
    ] {
        let report = delivery(root, layer, "bleed 3mm\n  margin 1mm", true);
        let print = &report["files"][0];
        let bleed = &print["pages"][0]["bleed"];
        assert_eq!(bleed["status"], "passed");
        assert_eq!(bleed["requested_mm"], 3.);
        assert_eq!(bleed["available_mm"], mm);
        let pdf = lopdf::Document::load(root.join("build").join(print["path"].as_str().unwrap()))
            .unwrap();
        let page = pdf.get_dictionary(pdf.get_pages()[&1]).unwrap();
        for (key, w) in [
            ("TrimBox", 30.),
            ("BleedBox", 30. + 2. * mm),
            ("MediaBox", 32. + 2. * mm),
        ] {
            let b = page.get(key.as_bytes()).unwrap().as_array().unwrap();
            let width = (b[2].as_float_f64().unwrap() - b[0].as_float_f64().unwrap()) * 25.4 / 72.;
            assert!((width - w).abs() < 0.002, "{key} {width}");
        }
    }
}

#[test]
fn named_edges_are_exact_and_occlusion_blocks_claims() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let layers = r#"draw.fill(paper.rect((0mm,-4mm),(34mm,24mm)),color.black()), draw.bleed(ground,edges = [left],id = "spine"), draw.bleed(ground,edges = [top],id = "head")"#;
    let report = delivery(root, layers, "bleed 4mm", true);
    let page = &report["files"][0]["pages"][0];
    assert_eq!(page["bounds_mm"], serde_json::json!([-4., -4., 34., 24.]));
    let edges = &page["bleed"]["edges"];
    for (side, expect) in [("left", 4.), ("top", 4.), ("bottom", 4.), ("right", 4.)] {
        assert_eq!(edges[side]["available_mm"], expect);
    }
    let file = root.join("build/card.pdf");
    let previous = fs::read(&file).unwrap();
    for layer in [
        "ground",
        "draw.clip(sheet.region,draw.bleed(ground))",
        "draw.group([draw.bleed(ground)],opacity = 0.5)",
        "draw.bleed(ground),draw.knockout(paper.rect((-1mm,2mm),(2mm,2mm)))",
        "manual,draw.group([draw.knockout(paper.rect((-2mm,10mm),(1mm,2mm)))])",
        "draw.bleed(ground,edges = [left,left])",
        "draw.bleed(ground,edges = [draw.path((0mm,0mm),[draw.line((0mm,5mm))])])",
    ] {
        let result = delivery(root, layer, "bleed 3mm", false);
        assert!(
            result["diagnostics"].to_string().contains("bleed"),
            "{result}"
        );
        assert_eq!(fs::read(&file).unwrap(), previous);
    }
}
