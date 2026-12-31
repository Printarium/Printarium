mod guide;
use printarium::{diagnostic::Diagnostic, eval, ir::*, loader};
use std::path::Path as FilePath;

#[test]
fn packaging_sleeve_matches_documented_creases_and_seam() {
    let root = FilePath::new(env!("CARGO_MANIFEST_DIR"));
    let entry = root.join("main.pf");
    let source = guide::example(
        include_str!("../library/packaging/README.md"),
        "sleeve/main.pf",
    );
    let overlay = [(entry.clone(), source)].into_iter().collect();
    let program = loader::load_with(&entry, Some(root), &overlay).unwrap();
    let design = eval::evaluate(&program).unwrap();
    let sheet = &design[0];
    let top = printarium::topology::resolve(sheet).unwrap();
    let mm = 1_000_000;
    assert_eq!(top.bounds, ((0, 0), (160 * mm, 90 * mm)));
    assert_eq!(top.marks.len(), 3);
    for x in [60, 80, 140] {
        assert!(top.marks.iter().any(|(name, a, b)| {
            name == "crease" && a.0 == x * mm && b.0 == a.0 && (b.1 - a.1).abs() == 90 * mm
        }));
    }
    let faces = printarium::pose::solve(sheet, &top).unwrap();
    assert_eq!(faces.len(), 4);
    assert_eq!(faces[2].at((80 * mm, 0)), [60., 0., -20.]);
    for y in [0, 90 * mm] {
        assert_eq!(faces[3].at((160 * mm, y)), faces[0].at((0, y)));
    }
}

#[test]
fn topology_from_pf_matches_reference_lengths() {
    for (name, area, cut, crease) in [
        ("fold", 6000, 320, 60),
        ("box", 13350, 500, 390),
        ("carton/flat", 15610, 596, 636),
    ] {
        let design = sample(name);
        let top = printarium::topology::resolve(&design[0]).unwrap();
        let mm = |a: Point, b: Point| {
            assert!(a.0 == b.0 || a.1 == b.1);
            ((a.0 - b.0).abs() + (a.1 - b.1).abs()) / 1_000_000
        };
        assert_eq!(top.cuts.iter().map(|&(a, b)| mm(a, b)).sum::<i64>(), cut);
        assert_eq!(
            top.marks.iter().map(|(_, a, b)| mm(*a, *b)).sum::<i64>(),
            crease
        );
        let signed: i128 = top
            .boundaries
            .iter()
            .filter(|b| b.right.is_none())
            .map(|b| {
                let ((x, y), (u, v)) = b.edge;
                i128::from(x) * i128::from(v) - i128::from(u) * i128::from(y)
            })
            .sum();
        assert_eq!(signed, area * 2_000_000_000_000);
    }
}

fn sample(name: &str) -> Design {
    let root = FilePath::new("tests/fixtures");
    let p = loader::load(&root.join(format!("{name}.pf")), Some(root)).unwrap();
    eval::evaluate(&p).unwrap()
}

fn material_sample(body: &str) -> Result<Design, Diagnostic> {
    let root = FilePath::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let entry = root.join("material.pf");
    let source = format!(
        r#"import geometry as g
a = g.rect(0mm, 0mm, 10mm, 5mm)
b = g.rect(10mm, 0mm, 10mm, 5mm)
{body}"#
    );
    let overlay = [(entry.clone(), source)].into_iter().collect();
    eval::evaluate(&loader::load_with(&entry, Some(&root), &overlay)?)
}

#[test]
fn blank_retains_material_paths_and_collects_checks_without_solving() {
    let design = material_sample(
        r##"j = form.cylinder(0, 1, 2mm, 180deg, "crease")
piece = form.fold([a + [g.circle(2mm, 2mm, 1mm)], b], [j], thickness = 0.4mm)
flat = form.pose(piece, [(0, 1, 0deg)])
p = form.point(flat, 1, (12mm, 2mm))
zone = g.rect(p[0], p[1], 1mm, 1mm)
ink = draw.fill(flat.region, color.rgb("#006644"))
layer = form.place(flat, 1, ink)
checks = [fit.gap(0, 1, 0.1mm), fit.bond(1, 0, zone, 0.05mm), fit.contact(1, "piece", 0)]
emit [instance("piece", part(piece)), part(blank = flat, front = [layer], checks = checks)]
"##,
    )
    .unwrap();
    let s = &design[1];
    assert!(design[0].material.angles.is_empty());
    assert_eq!(s.joints[0].angle, 180_000_000);
    assert_eq!(s.joints[0].mark, "crease");
    assert_eq!(s.material.angles[&0], 0);
    assert_eq!(s.material.thickness, 400_000);
    assert_eq!(s.material.widths, [2_000_000]);
    let Layer::Fill { region, .. } = s.front.layers[0].as_ref() else {
        panic!()
    };
    assert_eq!(region.len(), 3);
    for (p, q) in region.iter().zip(s.faces.iter().flatten()) {
        assert!(std::sync::Arc::ptr_eq(p, q));
    }
    assert!(matches!(&s.checks[..], [
        Check::Gap { inner: 0, outer: 1, clearance: 100_000 },
        Check::Bond { inner: 1, outer: 0, region, separation: 50_000 },
        Check::Contact { face: 1, other: (0, 0), separation: 0 }
    ] if region[0].start == (12_000_000, 2_000_000)));
}

#[test]
fn repeated_material_inputs_are_bounded_before_expanding_shared_arrays() {
    // The PF lists are shared, but copying each of 4096 regions with
    // 4096 paths would allocate at least 64 MiB even on a 32-bit host.
    let mut input = "r0 = a".to_owned();
    for i in 0..12 {
        input.push_str(&format!("\nr{} = r{i} + r{i}", i + 1));
    }
    for (item, operation) in [
        ("r12", "form.fold(xs12)"),
        (
            "fit.bond(0, 1, r12, 0mm)",
            "part(form.fold([a]), checks = xs12)",
        ),
    ] {
        let mut source = format!("{input}\nxs0 = [{item}]");
        for i in 0..12 {
            source.push_str(&format!("\nxs{} = xs{i} + xs{i}", i + 1));
        }
        let run = |expr: &str| {
            material_sample(&format!(
                "{source}\nunused = {expr}\nemit [part(form.fold([a]))]"
            ))
        };
        run(&operation.replace("xs12", "xs2")).unwrap();
        let d = run(operation).unwrap_err();
        assert!(d.message.contains("memory budget"), "{d}");
        assert_eq!(d.span.end - d.span.start, operation.len());
    }
}

#[test]
fn material_constructor_errors_point_to_the_call() {
    for (expr, problem) in [
        ("form.fold([], [])", "at least one face"),
        ("form.fold([a], thickness = -1mm)", "thickness"),
        ("form.develop([a], [], 0mm, 0mm, \"auto\")", "corners"),
        ("form.cylinder(0, 1, 0mm, 90deg)", "bend width"),
        ("form.cylinder(1, 0, 1mm, 0deg, \"cut\")", "reserved marks"),
        ("form.point(form.fold([a]), 1, (0mm, 0mm))", "out of bounds"),
        (
            "form.pose(form.fold([a, b], [paper.join(0, 1, 0deg)]), [(0, 1, 0deg), (1, 0, 0deg)])",
            "duplicate joint pose",
        ),
    ] {
        let d = material_sample(&format!("unused = {expr}\nemit []")).unwrap_err();
        assert!(d.message.contains(problem), "{expr}: {d}");
        assert_eq!(d.span.end - d.span.start, expr.len(), "{d}");
    }
}

#[test]
fn strict_evaluation_and_ink_data() {
    let card = sample("recursion");
    assert_eq!(card.len(), 1);
    let ring = &card[0].faces[0][0];
    assert_eq!(ring.start, (0, 0));
    assert_eq!(ring.segments[1].end(), (42_000_000, 42_000_000));
    assert_eq!(ring.segments.len(), 4);
    let Layer::Fill {
        region,
        color,
        overprint,
    } = card[0].front.layers[0].as_ref()
    else {
        panic!()
    };
    assert!(!overprint);
    assert_eq!(
        color,
        &Color::Appearance(Appearance::Rgb([0xdf, 0x6c, 0x31]))
    );
    assert!(std::sync::Arc::ptr_eq(ring, &region[0]));
    let fold = sample("fold");
    assert_eq!(fold[0].joints[0].angle, 90_000_000);
    let Layer::Fill { region, .. } = fold[0].front.layers[0].as_ref() else {
        panic!()
    };
    assert!(matches!(
        region[0].segments[..],
        [Segment::Arc {
            center: (95_000_000, 55_000_000),
            ..
        }]
    ));
}

#[test]
fn geometry_does_not_consume_fixed_art() {
    let sheets = sample("carton/flat");
    assert_eq!(sheets.len(), 2);
    assert_eq!(sheets[0].faces.len(), 13);
    assert_eq!(sheets[0].joints.len(), 12);
    assert_eq!(sheets[1].pose.origin, [92_000_000, 96_000_000, -15_000_000]);
    let Layer::Transform(_, title) = sheets[0].front.layers[2].as_ref() else {
        panic!()
    };
    let Layer::Resource(graphic) = title.as_ref() else {
        panic!()
    };
    assert_eq!(graphic.size, Some((58_000_000, 20_000_000)));
    let Art::Typst { params, .. } = &graphic.art else {
        panic!()
    };
    assert_eq!(params[1], ("pieces".to_string(), "24".to_string()));
}

#[test]
fn eval_failures_pass_static_checks_and_keep_locations() {
    let root = FilePath::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (name, expr, reason) in [
        ("limit", "range(999999999)", "budget"),
        (
            "segment",
            "draw.path((5mm, 0mm), [draw.arc((0mm, 0mm), (0mm, 6mm))], closed = true)",
            "radius",
        ),
        ("tint", r#"color.tint([(color.ink("Black"), 1.2)])"#, "tint"),
        (
            "overprint",
            r##"draw.stroke(face[0], color.rgb("#000000"), 0.3mm, overprint = true)"##,
            "overprint",
        ),
    ] {
        let file = format!("{name}.pf");
        let entry = root.join(&file);
        let source = format!(
            r#"import geometry as g
face = g.rect(0mm, 0mm, 20mm, 20mm)
invalid = {expr}
emit []"#
        );
        let overlay = [(entry.clone(), source)].into();
        let program = loader::load_with(&entry, Some(&root), &overlay).unwrap();
        printarium::check::check(&program).unwrap();
        let err = eval::evaluate(&program).unwrap_err();
        assert!(err.message.contains(reason), "{err}");
        assert!(err.start.line > 1 && err.path.ends_with(&file), "{err}");
    }
}

#[test]
fn lazy_booleans_strict_bindings_and_named_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("input.pf");
    let run = |binding: &str| {
        std::fs::write(
            &entry,
            format!(
                r#"choose(a: Length, b: Length): Length =
  if false and (1/0 == 0)
    b
  else
    a
x=choose(b = 1mm, a = 3mm)
unused={binding}
p=draw.path((0mm,0mm),[draw.line((x,0mm)),draw.line((x,x))],closed = true)
emit [part(form.fold([[p]]))]"#
            ),
        )
        .unwrap();
        eval::evaluate(&loader::load(&entry, None).unwrap())
    };
    assert!(run("1/0").unwrap_err().message.contains("division by zero"));
    assert!(
        run("[1,2][2]")
            .unwrap_err()
            .message
            .contains("out of bounds")
    );
    let s = run("true or (1/0 == 0)").unwrap();
    assert_eq!(s[0].faces[0][0].segments[0].end(), (3_000_000, 0));
}
