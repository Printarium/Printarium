//! Resolve part names during evaluation and check assembly geometry in the model.
use printarium::{eval, loader, model};
use std::{fs, path::Path, process::Command, sync::Arc};

fn write_source(dir: &Path, source: &str) {
    fs::write(
        dir.join("geometry.pf"),
        include_str!("fixtures/geometry.pf"),
    )
    .unwrap();
    fs::write(
        dir.join("assembly.pf"),
        format!(
            r#"import geometry as g
{source}"#
        ),
    )
    .unwrap();
}

fn build(source: &str) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    write_source(dir.path(), source);
    let entry = dir.path().join("assembly.pf");
    let program = loader::load(&entry, None).unwrap();
    let mut job = eval::prepare(&program).unwrap();
    model::build(&job.design, &mut job.resources).map(|_| ())
}

// Four identical turns cancel their bend allowances. Face 4 lies 4 − 3.5 mm
// below face 0. Each face has a different hole inside the projected overlap.
fn sleeve(checks: &str) -> Result<(), String> {
    build(&format!(
        r#"net = form.fold([
    g.rect(0mm, 0mm, 10mm, 8mm) + g.rect(3mm, 3mm, 1mm, 1mm),
    g.rect(10mm, 0mm, 4mm, 8mm),
    g.rect(14mm, 0mm, 10mm, 8mm),
    g.rect(24mm, 0mm, 3.5mm, 8mm),
    g.rect(27.5mm, 0mm, 8mm, 8mm) + g.rect(32.5mm, 3mm, 1mm, 1mm),
], joints = [paper.join(0,1,90deg), paper.join(1,2,90deg),
            paper.join(2,3,90deg), paper.join(3,4,90deg)],
    thickness = 0.4mm, radius = 0.3mm)
emit [part(net, checks = [{checks}])]"#
    ))
}

#[test]
fn gap_is_a_signed_minimum_between_surfaces() {
    sleeve("fit.gap(4,0,0.1mm), fit.gap(4,0,0mm)").unwrap();
    for check in [
        "fit.gap(4,0,0.100002mm)",
        "fit.gap(0,4,0mm)",
        "fit.gap(4,1,0mm)",
        "fit.gap(4,4,0mm)",
        "fit.gap(4,0,-0.1mm)",
    ] {
        let error = sleeve(check).unwrap_err();
        assert!(error.contains("fit.gap"), "{error}");
    }
}

#[test]
fn bond_requires_both_flat_regions_to_cover_all_of_the_glue() {
    sleeve(
        "fit.bond(4,0,g.rect(29mm,1mm,5mm,5mm) +
            g.rect(30.5mm,3mm,1mm,1mm) + g.rect(32.5mm,3mm,1mm,1mm),0.1mm)",
    )
    .unwrap();
    for area in [
        "g.rect(29mm,1mm,3mm,5mm)",   // buried hole in face 0
        "g.rect(32mm,1mm,2mm,5mm)",   // buried hole in face 4
        "g.rect(27.6mm,1mm,2mm,5mm)", // extends into a bend
    ] {
        let error = sleeve(&format!("fit.bond(4,0,{area},0.1mm)")).unwrap_err();
        assert!(
            error.contains("fit.bond") && error.contains("glue region"),
            "{error}"
        );
    }
    let error = sleeve("fit.bond(4,0,g.rect(29mm,1mm,1mm,1mm),0.09mm)").unwrap_err();
    assert!(
        error.contains("fit.bond") && error.contains("clearance"),
        "{error}"
    );
}

// A quarter turn about Z also rules out comparing unfolded bounding boxes.
fn seal(x: &str, z: &str, other: &str, face: usize, y_axis: &str) -> String {
    format!(
        r#"base = form.fold([g.rect(0mm,0mm,8mm,8mm) + g.rect(2mm,2mm,4mm,4mm)], thickness = 0.4mm)
label = form.fold([g.rect(0mm,0mm,2mm,2mm)], thickness = 0.08mm)
sticker = part(label, checks = [fit.contact(0, "{other}", {face}, 0.04mm)])
emit [instance("base", part(base)),
      instance("label", sticker, pose = (({x},2mm,{z}), (0.0,1.0,0.0), {y_axis}))]"#
    )
}

#[test]
fn contact_requires_a_known_distinct_part_before_model_generation() {
    let dir = tempfile::tempdir().unwrap();
    for (other, reason) in [
        ("absent", "unknown part absent"),
        ("label", "contact requires a different part"),
    ] {
        let source = seal("8mm", "0.28mm", other, 0, "(-1.0,0.0,0.0)");
        write_source(dir.path(), &source);
        let program = loader::load(&dir.path().join("assembly.pf"), None).unwrap();
        let error = eval::evaluate(&program).unwrap_err();
        assert!(error.message.contains(reason), "{error}");
    }
}

#[test]
fn cross_part_contact_requires_the_named_side_offset_and_positive_area() {
    let axis = "(-1.0,0.0,0.0)";
    for z in ["0.28mm", "0.279999mm", "0.280001mm"] {
        build(&seal("8mm", z, "base", 0, axis)).unwrap();
    }
    for (x, z, face, y, reason) in [
        ("4mm", "0.28mm", 0, axis, "projections"), // wholly in the hole
        ("10mm", "0.28mm", 0, axis, "projections"), // edge contact only
        ("8mm", "0.280002mm", 0, axis, "clearance"),
        ("8mm", "0.279998mm", 0, axis, "clearance"),
        ("8mm", "-0.28mm", 0, axis, "clearance"),
        ("6mm", "0.28mm", 0, "(1.0,0.0,0.0)", "normals"),
        ("8mm", "0.28mm", 1, axis, "index"),
    ] {
        let error = build(&seal(x, z, "base", face, y)).unwrap_err();
        assert!(
            error.contains("fit.contact") && error.contains(reason),
            "{error}"
        );
        assert!(
            error.contains("sheet 1 face 0") && error.contains(&format!("sheet 0 face {face}")),
            "{error}"
        );
    }
}

#[test]
fn failed_contact_preserves_the_last_model_and_does_not_block_flat_output() {
    let dir = tempfile::tempdir().unwrap();
    let run = |target: &str| {
        Command::new(env!("CARGO_BIN_EXE_prtm"))
            .current_dir(dir.path())
            .args(["build", "assembly.pf", "--view", target, "--out", target])
            .output()
            .unwrap()
    };
    // Both planes have normal (0.8,0,0.6). The label is 0.24 mm above
    // its base at zero adhesive thickness and refers forward in emit order.
    let scene = r#"base = form.fold([g.rect(0mm,0mm,8mm,8mm)], thickness = 0.4mm)
label = form.fold([g.rect(0mm,0mm,2mm,2mm)], thickness = 0.08mm)
x = (0.6,0.0,-0.8)
y = (0.0,1.0,0.0)
sticker = part(label, checks = [fit.contact(0, "base", 0)])
emit [instance("label", sticker, pose = ((0.192mm,0mm,0.144mm),x,y)),
      instance("base", part(base), pose = ((0mm,0mm,0mm),x,y))]"#;
    write_source(dir.path(), scene);
    let output = run("model");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let glb = dir.path().join("model/model.glb");
    let bytes = fs::read(&glb).unwrap();
    assert!(bytes.starts_with(b"glTF"));

    write_source(dir.path(), &scene.replace("0.192mm", "0.3mm"));
    let error = run("model");
    assert!(!error.status.success());
    assert!(String::from_utf8_lossy(&error.stderr).contains("fit.contact"));
    assert_eq!(fs::read(glb).unwrap(), bytes);
    assert!(run("tool").status.success());
}

#[test]
fn pine_penetrations_identify_both_faces_even_without_explicit_checks() {
    let root = Path::new("tests/fixtures");
    let program = loader::load(&root.join("carton/board.pf"), Some(root)).unwrap();
    let mut job = eval::prepare(&program).unwrap();
    for sheet in &mut job.design {
        Arc::get_mut(sheet).unwrap().checks.clear();
    }

    // Underfold only the left tongue. Its tip enters the back panel.
    let body = Arc::get_mut(&mut job.design[0]).unwrap();
    let hinge = body
        .joints
        .iter()
        .position(|j| (j.a, j.b) == (5, 7))
        .unwrap();
    body.material.angles.insert(hinge, 88_000_000);
    let error = model::build(&job.design, &mut job.resources).unwrap_err();
    assert!(
        error.contains("sheet 0 face 2 and sheet 0 face 7") && error.contains("intersect"),
        "{error}"
    );

    // Restore the box, then push only the separate seal through the back.
    Arc::get_mut(&mut job.design[0])
        .unwrap()
        .material
        .angles
        .remove(&hinge);
    Arc::get_mut(&mut job.design[1]).unwrap().pose.origin[2] += 90_000;
    let error = model::build(&job.design, &mut job.resources).unwrap_err();
    assert!(
        error.contains("sheet 0 face 2 and sheet 1 face 0") && error.contains("intersect"),
        "{error}"
    );
}
