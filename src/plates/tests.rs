use super::*;
use crate::{
    eval,
    ir::{Cover, Design, Path, Segment},
    loader,
};

fn design(name: &str) -> Design {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let program = loader::load(&root.join(name), Some(&root)).unwrap();
    eval::evaluate(&program).unwrap()
}

const MM: i64 = 1_000_000;

fn coatings(recipe: &str) -> eval::Prepared {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let entry = root.join("coatings.pf");
    let source = r#"left = paper.rect((0mm, 0mm), (20mm, 20mm))
a = finish.level(left, 0.75)
b = finish.level(paper.disk((20mm, 10mm), 10mm), 0.25)
u = finish.union(a, b)
d = finish.subtract(a, b)
either = finish.cover("varnish", u, id = "either")
difference = finish.cover("varnish", d, id = "difference")
nested = finish.cover("varnish", finish.intersect(d, u), id = "nested")
label = part(paper.flat((30mm, 20mm)), marks = [
    finish.ink(color.ink("Opaque White", color.lab(100.0,0.0,0.0)), finish.solid(left), under = true, id = "base"),
    either, step.after(difference, either), step.after(nested, difference),
])
emit [instance("label", label)]"#
        .replace("varnish", recipe);
    let overlay = [(entry.clone(), source)].into();
    let program = loader::load_with(&entry, Some(&root), &overlay).unwrap();
    eval::prepare(&program).unwrap()
}

#[test]
fn fractional_covers_preserve_curves_and_pass_identity() {
    let mut job = coatings("varnish");
    let art = &job.design[0].front;
    assert!(art.layers.is_empty());
    for (id, expected) in [
        ("base", [1., 1., 0.]),
        ("either", [0.75, 0.8125, 0.25]),
        ("difference", [0.75, 0.5625, 0.]),
        ("nested", [0.5625, 0.45703125, 0.]),
    ] {
        let cover = art
            .covers
            .iter()
            .find(|c| c.id.as_deref() == Some(id))
            .unwrap();
        assert_eq!(
            [5, 15, 25].map(|x| sample(&cover.layers, (x * MM, 10 * MM), true)
                .unwrap()
                .alpha),
            expected,
            "{id}"
        );
    }
    let (files, data) = crate::artwork::build(
        crate::ir::DesignView {
            parts: &job.design,
            groups: &job.groups,
        },
        &mut job.resources,
        crate::artwork::Target::Artwork,
    )
    .unwrap();
    assert!(
        files
            .iter()
            .all(|(name, bytes)| name.ends_with(".pdf") && bytes.starts_with(b"%PDF-"))
    );
    let side = &data["sides"][0];
    assert_eq!(side["part"], "label");
    assert_eq!(side["inks"], serde_json::json!(["Opaque White"]));
    let masks = side["coverage"].as_array().unwrap();
    assert_eq!(masks.len(), 4);
    assert_eq!(
        masks.iter().find(|m| m["id"] == "base").unwrap()["ink"],
        "Opaque White"
    );
    assert_eq!(
        masks
            .iter()
            .map(|m| m["file"].as_str().unwrap())
            .collect::<HashSet<_>>()
            .len(),
        4
    );
}

#[test]
fn a_custom_cover_keeps_its_exact_recipe_and_individual_step_names() {
    let mut job = coatings("studio.frost@1");
    let (_, report) = crate::artwork::build(
        crate::ir::DesignView {
            parts: &job.design,
            groups: &job.groups,
        },
        &mut job.resources,
        crate::artwork::Target::Artwork,
    )
    .unwrap();
    let passes: Vec<_> = report["sides"][0]["coverage"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["recipe"] == "studio.frost@1")
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(passes, ["either", "difference", "nested"]);
}

#[test]
fn ten_cells_and_independent_varnish() {
    let sample_card = design("swatches.pf");
    let side = &sample_card[0].front;
    validate(side).unwrap();
    let varnish = &side
        .covers
        .iter()
        .find(|c| c.recipe == "varnish")
        .unwrap()
        .layers;
    let plates = [
        "Cyan",
        "Magenta",
        "Yellow",
        "Black",
        "Pine Green",
        "Opaque White",
    ];
    for (x, y, expected) in [
        (10, 30, [0.8, 0.3, 0., 0., 0., 0.]),
        (30, 30, [0.8, 0.3, 0., 1., 0., 0.]),
        (50, 30, [0., 0.3, 0., 1., 0., 0.]),
        (70, 30, [0., 0., 0., 1., 0., 0.]),
        (90, 30, [0.8, 0.3, 0., 0., 0.6, 0.]),
        (10, 10, [0., 0., 0., 0., 0.5, 0.]),
        (30, 10, [0., 0., 0., 0., 0.9, 0.]),
        (50, 10, [0., 0., 0., 0., 0., 1.]),
        (70, 10, [0.; 6]),
        (90, 10, [0.; 6]),
    ] {
        let point = (x * MM, y * MM);
        let v = sample(&side.layers, point, false).unwrap();
        assert_eq!(plates.map(|plate| v.tint(plate)), expected, "{x},{y}");
        let lab = (x, y) == (90, 10);
        assert_eq!(
            sample(varnish, point, true).unwrap().alpha,
            if lab { 1. } else { 0. }
        );
        assert_eq!(
            v.appearance,
            lab.then_some(Appearance::Lab([42., -32., 18.]))
        );
        if y == 30 && [30, 50].contains(&x) {
            let sum: f64 = plates[..4].iter().map(|p| v.tint(p)).sum();
            assert_eq!(sum * 100., if x == 30 { 210. } else { 130. });
        }
    }
}

#[test]
fn conflicting_definitions_wait_for_an_impression() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let entry = root.join("conflict.pf");
    let source = r##"import geometry as g
a = color.ink("Pine Green", color.rgb("#155444"))
b = color.ink("Pine Green", color.rgb("#E68E42"))
marks = [
    draw.fill(g.rect(0mm, 0mm, 20mm, 20mm), color.tint([(a, 1.0)])),
    draw.fill(g.rect(20mm, 0mm, 20mm, 20mm), color.tint([(b, 1.0)])),
]
emit [part(form.fold([g.rect(0mm, 0mm, 40mm, 20mm)]), front = marks)]"##;
    let overlay = [(entry.clone(), source.into())].into();
    let program = loader::load_with(&entry, Some(&root), &overlay).unwrap();
    let conflict = eval::evaluate(&program).unwrap();
    let message = validate(&conflict[0].front).unwrap_err();
    for name in ["Pine Green", "ink[0]", "ink[1]"] {
        assert!(message.contains(name), "{message}");
    }
    assert!(validate(&conflict[0].reverse).is_ok());
}

#[test]
fn unresolved_art_cannot_be_sampled_as_native_ink() {
    let pine = design("carton/flat.pf");
    validate(&pine[0].front).unwrap();
    assert!(sample(&pine[0].front.layers, (0, 0), false).is_err());
}

fn square() -> Arc<Path> {
    Arc::new(Path {
        start: (0, 0),
        segments: vec![
            Segment::Line((100, 0)),
            Segment::Line((100, 100)),
            Segment::Line((0, 100)),
        ],
        closed: true,
    })
}
fn black(level: f64) -> Color {
    Color::Tints(vec![(
        Ink {
            name: "Black".into(),
            alternate: None,
        },
        level,
    )])
}
fn paint(color: Color, overprint: bool) -> Arc<Layer> {
    Arc::new(Layer::Fill {
        region: vec![square()],
        color,
        overprint,
    })
}
fn group(layers: Vec<Arc<Layer>>, opacity: f64) -> Arc<Layer> {
    Arc::new(Layer::Group { layers, opacity })
}

#[test]
fn omitted_explicit_zero_and_group_knockout_differ() {
    for (top, expect) in [
        (paint(black(0.), true), 0.),
        (paint(Color::Tints(vec![]), true), 0.8),
        (paint(Color::Tints(vec![]), false), 0.),
        (group(vec![paint(black(1.), false)], 0.), 0.8),
        (group(vec![paint(Color::Tints(vec![]), false)], 0.5), 0.4),
    ] {
        let side = vec![paint(black(0.8), false), top];
        assert_eq!(
            sample(&side, (10, 20), false).unwrap().tint("Black"),
            expect
        );
    }
}

#[test]
fn empty_groups_preserve_levels_and_nested_conflicts_keep_both_paths() {
    let side = vec![paint(black(0.73), false), group(vec![], 0.14)];
    assert_eq!(sample(&side, (10, 10), false).unwrap().tint("Black"), 0.73);
    let solid = |level| {
        Color::Tints(vec![(
            Ink {
                name: "Spot".into(),
                alternate: Some(Appearance::Rgb([level, 0, 0])),
            },
            1.,
        )])
    };
    let side = Artwork {
        layers: vec![
            paint(solid(0), false),
            group(vec![paint(solid(255), false)], 0.),
        ],
        ..Default::default()
    };
    let message = validate(&side).unwrap_err();
    assert!(message.contains("ink[0]") && message.contains("ink[1][0]"));
}

#[test]
fn process_mask_uses_alpha_after_clipping_and_transformation() {
    let matrix = (2., 0., 0., 1., 100, 30);
    for value in [0, 255] {
        let fill = paint(Color::Appearance(Appearance::Rgb([value; 3])), false);
        let mask = group(vec![fill.clone(), fill], 0.5);
        let layer = Arc::new(Layer::Transform(
            matrix,
            Arc::new(Layer::Clip(vec![square()], mask)),
        ));
        let mask = [layer];
        assert_eq!(sample(&mask, (260, 50), true).unwrap().alpha, 0.5);
        assert_eq!(sample(&mask, (80, 90), true).unwrap().alpha, 0.);
    }
    let illegal = group(vec![paint(black(0.), true)], 0.);
    let cover = Cover {
        recipe: "foil".into(),
        layers: vec![illegal],
        ..Default::default()
    };
    assert!(
        validate(&Artwork {
            covers: vec![cover],
            ..Default::default()
        })
        .is_err()
    );
}

#[test]
fn coverage_obeys_holes_and_flat_stroke_caps() {
    let circle = Arc::new(Path {
        start: (60, 50),
        segments: vec![Segment::Arc {
            center: (50, 50),
            to: (60, 50),
            ccw: true,
        }],
        closed: true,
    });
    let shape = Arc::new(Layer::Fill {
        region: vec![square(), circle],
        color: black(1.),
        overprint: false,
    });
    let side = vec![shape];
    assert_eq!(sample(&side, (50, 50), false).unwrap().tint("Black"), 0.);
    assert_eq!(sample(&side, (75, 50), false).unwrap().tint("Black"), 1.);
    let line = Arc::new(Path {
        start: (0, 0),
        segments: vec![Segment::Line((100, 0)), Segment::Line((100, 100))],
        closed: false,
    });
    let stroke = Arc::new(Layer::Stroke {
        path: line,
        width: 10,
        color: black(1.),
        overprint: false,
    });
    let side = vec![stroke];
    assert_eq!(sample(&side, (-1, 0), false).unwrap().tint("Black"), 0.);
    assert_eq!(sample(&side, (103, -3), false).unwrap().tint("Black"), 1.);
    assert_eq!(sample(&side, (103, 101), false).unwrap().tint("Black"), 0.);
}

#[test]
fn arc_and_cubic_contours() {
    let start = (0, 0);
    for edge in [
        Segment::Arc {
            center: (50, 0),
            to: (100, 0),
            ccw: false,
        },
        Segment::Cubic((0, 50), (100, 50), (100, 0)),
    ] {
        let path = Arc::new(Path {
            start,
            segments: vec![edge],
            closed: true,
        });
        let region = vec![path];
        assert!(inside(&region, (50., 20.)).unwrap());
        assert!(!inside(&region, (50., 60.)).unwrap());
    }
}
