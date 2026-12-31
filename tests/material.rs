use printarium::{eval, form, ir::*, loader, pose, topology};
use std::{path::Path as FilePath, sync::Arc};

fn pine() -> Design {
    let root = FilePath::new("tests/fixtures");
    let program = loader::load(&root.join("carton/board.pf"), Some(root)).unwrap();
    eval::evaluate(&program).unwrap()
}

#[test]
fn fixed_die_is_identical_across_flat_and_half_turn_poses() {
    let root = FilePath::new("tests/fixtures");
    let program = loader::load(&root.join("hinge.pf"), Some(root)).unwrap();
    let mut job = eval::prepare(&program).unwrap();
    let original = &job.design[0];
    let mut fold = link(0, 1, 180_000_000);
    fold.width = Some(2_000_000);
    let faces = original.faces.clone();
    assert!(
        form::develop(faces.clone(), vec![fold.clone()], 400000, 0, "strict")
            .unwrap_err()
            .contains("180°")
    );
    let b = form::fold(faces, vec![fold], 400000, 0).unwrap();
    assert_eq!(b.offsets, [(0, 0), (0, 0)]);
    assert!(Arc::ptr_eq(&b.faces[1][0], &original.faces[1][0]));
    let pdf = printarium::dieline::pdf(original).unwrap();
    let maps = printarium::textures::build(&job.design, &mut job.resources).unwrap();
    for angle in [180_000_000, 0, -180_000_000] {
        let current = form::pose(&b, &[(0, 1, angle)]).unwrap();
        let s = Arc::new(Part {
            faces: current.faces,
            joints: current.joints,
            material: current.material,
            ..Default::default()
        });
        let top = topology::resolve(&s).unwrap();
        assert_eq!(top.axes[0].len(), 2);
        assert_eq!(printarium::dieline::pdf(&s).unwrap(), pdf);
        assert_eq!(
            printarium::textures::build(std::slice::from_ref(&s), &mut job.resources).unwrap(),
            maps
        );
        let frames = pose::solve(&s, &top).unwrap();
        let [x, _, z] = frames[1].at((31_000_000, 0));
        if angle == 0 {
            assert_eq!((x, z), (31., 0.));
        } else {
            assert!((x - 29.).abs() < 1e-9);
            assert!((z + angle.signum() as f64 * 4. / std::f64::consts::PI).abs() < 1e-9);
        }
    }
}
#[test]
fn band_design_limits_are_checked_before_model_generation() {
    let faces = vec![rect(0, 0, 5000, 5000), rect(5000, 0, 5000, 5000)];
    let check = |angle, width| {
        let mut j = link(0, 1, angle);
        j.width = Some(width);
        form::fold(faces.clone(), vec![j], 400, 0)
    };
    assert!(check(180_000_000, 628).is_err());
    assert!(check(180_000_000, 629).is_ok());
    assert!(check(-180_000_001, 2000).is_err());
    assert!(check(0, 0).is_err());
    let b = check(0, 2000).unwrap();
    let b = form::pose(&b, &[(0, 1, 90_000_000)]).unwrap();
    let s = Part {
        faces: b.faces,
        joints: b.joints,
        material: b.material,
        ..Default::default()
    };
    let frames = pose::solve(&s, &topology::resolve(&s).unwrap()).unwrap();
    assert_eq!(frames[1].normal(), [1., 0., 0.]);
}

#[test]
fn pine_develops_twelve_bands_without_new_face_numbers() {
    let design = pine();
    let body = &design[0];
    assert_eq!(body.faces.len(), 13);
    assert_eq!(body.material.widths, [785_398; 12]);
    let top = topology::resolve(body).unwrap();
    assert_eq!(top.marks.len(), 12);
    let x = |i: usize| top.axes[i][0].0.0;
    let y = |i: usize| top.axes[i][0].0.1;
    assert_eq!(x(5) - x(4), 99_785_398);
    assert_eq!(y(3) - y(0), 44_785_398);
    assert_eq!(y(1) - y(2), 44_335_398);
    assert_eq!(x(7) - x(5), 14_285_398);
    assert_eq!(x(8) - x(4), 500_000);
    assert_eq!(body.tracks[0].1.start, (90_000_000, -19_570_796));
    let Check::Bond { region, .. } = &body.checks[6] else {
        panic!()
    };
    assert_eq!(region[0].start, (4_000_000, -65_906_194));
    assert_eq!(body.front.covers[0].recipe, "glue");
    let Layer::Fill { region: mask, .. } = body.front.covers[0].layers[0].as_ref() else {
        panic!()
    };
    assert!(Arc::ptr_eq(&region[0], &mask[0]));
    assert!(matches!(
        body.front.layers.last().unwrap().as_ref(),
        Layer::Transform((_, _, _, _, 214_602, -214_602), _)
    ));
    let poses = pose::solve(body, &top).unwrap();
    let y_glue = poses[3].at(region[0].start)[1];
    assert!((y_glue - 44.55).abs() < 1e-6);
    assert!((poses[4].at((0, 0))[1] - y_glue - 0.45).abs() < 1e-6);
}

fn rect(x: i64, y: i64, w: i64, h: i64) -> Region {
    vec![Arc::new(Path {
        start: (x, y),
        segments: vec![
            Segment::Line((x + w, y)),
            Segment::Line((x + w, y + h)),
            Segment::Line((x, y + h)),
        ],
        closed: true,
    })]
}

fn curved(sheet: &Part, face: usize) -> Result<printarium::surface::Surface, String> {
    let top = topology::resolve(sheet)?;
    let frames = pose::solve(sheet, &top)?;
    printarium::surface::build(sheet, &top, &frames, face)
}
fn fixed(faces: Vec<Region>, links: Vec<Link>) -> Part {
    let b = form::fold(faces, links, 400000, 300000).unwrap();
    Part {
        faces: b.faces,
        joints: b.joints,
        material: b.material,
        ..Default::default()
    }
}
#[test]
fn punched_band_preserves_both_axes_and_the_open_hole() {
    let root = FilePath::new("tests/fixtures");
    let program = loader::load(&root.join("hinge.pf"), Some(root)).unwrap();
    let faces = eval::evaluate(&program).unwrap()[0].faces.clone();
    let card = fixed(faces, vec![link(0, 1, 90_000_000)]);
    let left = curved(&card, 0).unwrap();
    let right = curved(&card, 1).unwrap();
    let mut matched = 0;
    for (i, &p) in left.points.iter().enumerate() {
        if p.0 != 30_000_000 {
            continue;
        }
        let j = right.points.iter().position(|q| *q == p).unwrap();
        for k in 0..3 {
            assert!((left.centers[i][k] - right.centers[j][k]).abs() < 1e-10);
            assert!((left.normals[i][k] - right.normals[j][k]).abs() < 1e-10);
        }
        matched += 1;
    }
    assert_eq!(matched, 4);
    for s in [left, right] {
        let mut area = 0.;
        for t in &s.triangles {
            let [a, b, c] = t.map(|i| s.points[i as usize]);
            let det = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
            assert!(det > 0);
            area += det as f64 / 2e12;
            let x = (a.0 + b.0 + c.0) as f64 / 3e6 - 30.;
            let y = (a.1 + b.1 + c.1) as f64 / 3e6 - 15.;
            assert!(x.hypot(y) > 4.995);
        }
        assert!((area - (900. - 12.5 * std::f64::consts::PI)).abs() < 0.08);
    }
}
#[test]
fn partial_axis_leaves_free_walls_and_does_not_weld_a_slit() {
    let mut s = fixed(
        vec![
            rect(0, 0, 8_000_000, 8_000_000),
            rect(8_000_000, 1_000_000, 3_000_000, 6_000_000),
        ],
        vec![link(0, 1, 90_000_000)],
    );
    s.tracks.push((
        "slit".into(),
        Arc::new(Path {
            start: (7_000_000, 4_000_000),
            segments: vec![Segment::Line((7_950_000, 4_000_000))],
            closed: false,
        }),
    ));
    let m = curved(&s, 0).unwrap();
    let mut exposed = 0;
    let mut banks = 0;
    for edge in &m.walls {
        let [a, b] = edge.map(|i| m.points[i as usize]);
        if a.0 == 8_000_000 && a.0 == b.0 {
            exposed += (a.1 - b.1).abs();
        }
        if a.1 == 4_000_000 && a.1 == b.1 {
            banks += (a.0 - b.0).abs();
        }
    }
    assert_eq!(exposed, 2_000_000);
    assert_eq!(banks, 1_900_000);
    let seam: Vec<_> = m
        .points
        .iter()
        .enumerate()
        .filter(|(_, p)| **p == (7_607_301, 4_000_000))
        .collect();
    assert_eq!(seam.len(), 2);
    assert_eq!(m.centers[seam[0].0], m.centers[seam[1].0]);
}
#[test]
fn fixed_die_never_cuts_away_overlapping_bands() {
    let r = rect(0, 0, 3_000_000, 3_000_000);
    let side = rect(3_000_000, 0, 3_000_000, 3_000_000);
    let top = rect(0, 3_000_000, 3_000_000, 3_000_000);
    let crease = link(0, 1, 90_000_000);
    let s = fixed(
        vec![r.clone(), side, top],
        vec![crease.clone(), link(0, 2, 90_000_000)],
    );
    assert!(curved(&s, 0).unwrap_err().contains("overlap"));
    let narrow = fixed(
        vec![r, rect(3_000_000, 0, 200_000, 3_000_000)],
        vec![crease],
    );
    assert!(curved(&narrow, 1).unwrap_err().contains("bend width"));
}

#[test]
fn a_bend_cannot_end_across_an_unbent_auxiliary_join() {
    let root = FilePath::new("tests/fixtures");
    let program = loader::load(&root.join("hinge.pf"), Some(root)).unwrap();
    let mut job = eval::prepare(&program).unwrap();
    let s = fixed(
        vec![
            rect(0, 0, 5_000_000, 5_000_000),
            rect(5_000_000, 0, 5_000_000, 5_000_000),
            rect(0, 5_000_000, 5_000_000, 5_000_000),
        ],
        vec![link(0, 1, 90_000_000), link(0, 2, 0)],
    );
    let error = printarium::model::build(&[Arc::new(s)], &mut job.resources).unwrap_err();
    assert!(error.contains("joint") && error.contains("bend"), "{error}");
}

#[test]
fn oblique_crease_preserves_the_seam_across_windings_and_joint_orders() {
    let axis = (12_000_000, 9_000_000);
    let triangle = |point, reverse| {
        let ends = if reverse {
            [point, axis]
        } else {
            [axis, point]
        };
        vec![Arc::new(Path {
            start: (0, 0),
            segments: ends.map(Segment::Line).into(),
            closed: true,
        })]
    };
    let seam = |card: &Part, face| {
        let surface = curved(card, face).unwrap();
        [(0, 0), axis].map(|point| {
            let i = surface.points.iter().position(|p| *p == point).unwrap();
            (surface.centers[i], surface.normals[i])
        })
    };
    let near = |p: Axis, q: Axis| p.into_iter().zip(q).all(|(x, y)| (x - y).abs() < 1e-9);
    // A 3:4:5 diagonal gives an outward direction of (0.6, -0.8, 0).
    // The center of the bend rotates the front normal by half the angle.
    let cos30 = 3f64.sqrt() / 2.;
    for (angle, normal) in [
        (-60_000_000, [-0.3, 0.4, cos30]),
        (0, [0., 0., 1.]),
        (60_000_000, [0.3, -0.4, cos30]),
    ] {
        for (left, right) in [(false, false), (false, true), (true, false), (true, true)] {
            for (a, b) in [(0, 1), (1, 0)] {
                let case = format!("angle={angle}, reversed=({left}, {right}), joint={a}–{b}");
                let card = fixed(
                    vec![
                        triangle((0, 9_000_000), left),
                        triangle((12_000_000, 0), right),
                    ],
                    vec![link(a, b, angle)],
                );
                for ((p, n), (q, m)) in seam(&card, 0).into_iter().zip(seam(&card, 1)) {
                    assert!(near(p, q), "{case}: {p:?} vs {q:?}");
                    assert!(near(n, normal) && near(m, normal), "{case}: {n:?}, {m:?}");
                }
            }
        }
    }
}
#[test]
fn all_pine_bands_have_a_planar_core_and_curved_skin() {
    for s in pine() {
        for f in 0..s.faces.len() {
            let m = curved(&s, f).unwrap();
            let n = pose::solve(&s, &topology::resolve(&s).unwrap()).unwrap()[f].normal();
            assert!(m.normals.contains(&n));
            assert!(m.normals.iter().any(|v| v != &n));
        }
    }
}
fn link(a: usize, b: usize, angle: i64) -> Link {
    Link {
        joint: Joint {
            a,
            b,
            angle,
            mark: "crease".into(),
        },
        width: None,
    }
}
#[test]
fn relief_is_explicit_and_cannot_remove_a_connection() {
    let faces = vec![
        rect(0, 0, 10000, 10000),
        rect(10000, 0, 10000, 10000),
        rect(0, 10000, 10000, 10000),
    ];
    let links = vec![link(0, 1, 90_000_000), link(2, 0, -90_000_000)];
    let apply = |mode| form::develop(faces.clone(), links.clone(), 400, 300, mode);
    assert!(apply("strict").unwrap_err().contains("relief"));
    assert!(apply("guess").is_err());
    let b = apply("relief").unwrap();
    assert_eq!(b.offsets, [(0, 0), (-214, 0), (0, -214)]);
    assert_eq!(b.point(2, (500, 10000)).unwrap(), (500, 9786));
    let mut tiny = faces.clone();
    tiny[1] = rect(10000, 9900, 10000, 100);
    assert!(
        form::develop(tiny, links.clone(), 400, 300, "relief")
            .unwrap_err()
            .contains("loses its shared edge")
    );
    assert!(
        form::develop(faces, links, 400, 10_000, "relief")
            .unwrap_err()
            .contains("consume the entire face")
    );
}

#[test]
fn inconsistent_net_displacements_reject_the_cycle() {
    let faces = vec![
        rect(0, 0, 10000, 10000),
        rect(10000, 0, 10000, 10000),
        rect(0, 10000, 10000, 10000),
        rect(10000, 10000, 10000, 10000),
    ];
    let joins = vec![
        link(0, 1, 90_000_000),
        link(0, 2, 90_000_000),
        link(1, 3, 90_000_000),
        link(2, 3, 60_000_000),
    ];
    assert!(
        form::develop(faces, joins, 400, 300, "relief")
            .unwrap_err()
            .contains("loop")
    );
}
