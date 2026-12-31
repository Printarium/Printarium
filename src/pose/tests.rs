use super::*;
use crate::{
    eval,
    ir::{Design, Joint, Path, Region, Segment},
    loader, topology,
};
use std::sync::Arc;

fn sample(file: &str) -> Design {
    let root = std::path::Path::new("tests/fixtures");
    let program = loader::load(&root.join(file), Some(root)).unwrap();
    eval::evaluate(&program).unwrap()
}
fn mm(x: i64, y: i64) -> Point {
    (x * 1_000_000, y * 1_000_000)
}

#[test]
fn signed_bands_are_reversible_and_tangent_at_both_ends() {
    let mut design = sample("fold.pf");
    let card = Arc::get_mut(&mut design[0]).unwrap();
    card.material.thickness = 400_000;
    card.material.widths = vec![785398];
    let width = card.material.widths[0] as f64 / 1e6;
    let d = width / 2.;
    let radius = width / std::f64::consts::FRAC_PI_2;
    let edge = (mm(60, 0), mm(60, 55));
    for sign in [-1, 1] {
        let angle = sign * 90_000_000;
        let k = sign as f64;
        card.material.angles.insert(0, angle);
        for _ in 0..2 {
            let p = poses(card);
            check(p[1].normal(), [k, 0., 0.]);
            check(
                p[1].at((60_392_699, 0)),
                [60. - d + radius, 0., -k * radius],
            );
            let q = mm(60, 10);
            let (c, n) = p[0].sample(q, edge, d, radians(angle) / 2.);
            let (c2, n2) = p[1].sample(q, (edge.1, edge.0), d, radians(angle) / 2.);
            check(c, c2);
            check(n, n2);
            let mid = std::f64::consts::FRAC_1_SQRT_2;
            check(n, [k * mid, 0., mid]);
            let face = |z| add(c, scale(z, n));
            assert!((norm(add(face(0.2), scale(-1., face(-0.2)))) - 0.4).abs() < 1e-10);
            let h = Hinge {
                first: 0,
                angle,
                axis: Some(edge),
                width: 2. * d,
                probe: q,
            };
            let inverse = p[1].fold(&h, 1);
            check(inverse.at(mm(0, 1)), [0., 1., 0.]);
            check(inverse.normal(), [0., 0., 1.]);
            let j = &mut card.joints[0];
            std::mem::swap(&mut j.a, &mut j.b);
        }
    }
    card.material.angles.insert(0, 0);
    check(poses(card)[1].at(mm(90, 5)), [90., 5., 0.]);
    assert_eq!(card.joints[0].angle, 90_000_000);
    assert_eq!(card.material.widths, [785398]);
    card.material.thickness = 600_000;
    card.material.angles.insert(0, 180_000_000);
    let top = topology::resolve(card).unwrap();
    assert!(
        solve(card, &top)
            .unwrap_err()
            .contains("positive inner radius")
    );
}
fn poses(sheet: &Part) -> Vec<Pose> {
    solve(sheet, &topology::resolve(sheet).unwrap()).unwrap()
}
fn check(actual: Axis, expected: Axis) {
    assert!(
        norm(add(actual, scale(-1., expected))) < 1e-9,
        "{actual:?} vs {expected:?}"
    );
}
fn bounds(sheet: &Part, poses: &[Pose]) -> (Axis, Axis) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for (region, pose) in sheet.faces.iter().zip(poses) {
        let path = &region[0];
        for p in std::iter::once(path.start).chain(path.segments.iter().map(Segment::end)) {
            let v = pose.at(p);
            for i in 0..3 {
                min[i] = min[i].min(v[i]);
                max[i] = max[i].max(v[i]);
            }
        }
    }
    (min, max)
}

#[test]
fn card_direction_and_perforated_axis() {
    let mut design = sample("fold.pf");
    let card = Arc::get_mut(&mut design[0]).unwrap();
    for _ in 0..2 {
        let p = poses(card);
        check(p[1].at(mm(95, 55)), [60., 55., -35.]);
        check(p[1].normal(), [1., 0., 0.]);
        let j = &mut card.joints[0];
        std::mem::swap(&mut j.a, &mut j.b);
    }
    let hinge = sample("hinge.pf");
    let top = topology::resolve(&hinge[0]).unwrap();
    assert_eq!(top.axes[0].len(), 2);
    let p = solve(&hinge[0], &top).unwrap();
    for (a, b) in &top.axes[0] {
        for &q in [a, b] {
            check(p[0].at(q), p[1].at(q));
        }
    }
    check(p[1].at(mm(60, 15)), [30., 15., -30.]);
}

#[test]
fn six_face_box_and_two_independent_pine_sheets() {
    let design = sample("box.pf");
    let p = poses(&design[0]);
    let (lo, hi) = bounds(&design[0], &p);
    check(lo, [0., 0., -15.]);
    check(hi, [100., 45., 0.]);
    check(p[5].normal(), [0., 0., -1.]);

    let pine = sample("carton/flat.pf");
    let body = poses(&pine[0]);
    let (lo, hi) = bounds(&pine[0], &body);
    check(lo, [0., 68., -15.]);
    check(hi, [100., 113., 0.]);
    check(body[11].at(mm(-5, 119)), [0., 108., -6.]);
    for (a, b) in [(3, 4), (7, 2), (8, 2)] {
        check(body[a].normal(), body[b].normal());
        let delta = add(body[a].at((0, 0)), scale(-1., body[b].at((0, 0))));
        assert!(dot(delta, body[b].normal()).abs() < 1e-9);
    }
    let tape = poses(&pine[1]);
    for side in &tape {
        check(side.at(mm(8, 5)), [100., 91., -15.]);
    }
    check(tape[0].normal(), body[2].normal());
    check(tape[1].normal(), body[6].normal());
    check(tape[0].at(mm(0, 5)), [92., 91., -15.]);
    check(tape[1].at(mm(14, 5)), [100., 91., -9.]);
}

#[test]
fn closure_uses_sorted_bfs_and_detects_rotation_at_a_fixed_endpoint() {
    let cycle = sample("cycle/closed.pf");
    let corner = poses(&cycle[0])[3].at(mm(20, 20));
    check(corner, [10., 20., -10.]);
    let mut failure = sample("cycle/conflict.pf");
    let sheet = Arc::get_mut(&mut failure[0]).unwrap();
    sheet.joints.reverse();
    let top = topology::resolve(sheet).unwrap();
    let error = solve(sheet, &top).unwrap_err();
    for text in [
        "0→1→3",
        "0→2→3",
        "10.000000000°",
        "(10, 10)",
        "displacement 0.000000000 mm",
    ] {
        assert!(error.contains(text), "{error}");
    }
    // Keep only the other route to measure the rejected pose off the axis.
    let edge = sheet.joints.remove(0);
    let width = sheet.material.widths.remove(0);
    let other = poses(sheet)[3].at(mm(20, 20));
    assert!((norm(add(corner, scale(-1., other))) - 1.743115).abs() < 5e-7);
    sheet.joints.insert(0, edge);
    sheet.material.widths.insert(0, width);
    let upper = sheet
        .joints
        .iter()
        .position(|j| j.a == 2 && j.b == 3)
        .unwrap();
    sheet.joints[upper].angle = 89_999_999;
    assert!(solve(sheet, &top).is_ok());
    sheet.joints[upper].angle = 89_999_998;
    assert!(solve(sheet, &top).is_err());
    sheet.joints[upper].angle = -90_000_000;
    assert!(solve(sheet, &top).unwrap_err().contains("180.000000000°"));
}

#[test]
fn diagonal_axis_is_invariant_to_winding_index_and_endpoint_order() {
    let triangle = |a, b, c| {
        vec![Arc::new(Path {
            start: a,
            segments: vec![Segment::Line(b), Segment::Line(c)],
            closed: true,
        })]
    };
    let (a, b, c) = (mm(10, 0), mm(0, 10), mm(10, 10));
    let mut sheet = Part {
        material: crate::ir::Material::ideal(2),
        faces: vec![
            triangle((0, 0), a, b),
            triangle(a, c, b),
            triangle(a, mm(14, 5), c),
        ],
        joints: vec![
            Joint {
                a: 0,
                b: 1,
                angle: 90_000_000,
                mark: String::new(),
            },
            Joint {
                a: 1,
                b: 2,
                angle: 0,
                mark: String::new(),
            },
        ],
        ..Part::default()
    };
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let original = poses(&sheet);
    check(original[1].at(c), [5., 5., -10. * h]);
    check(original[1].normal(), [h, h, 0.]);
    let remap = [0, 2, 1];
    sheet.faces.swap(1, 2);
    for face in &mut sheet.faces {
        Arc::get_mut(&mut face[0]).unwrap().segments.reverse();
    }
    for joint in &mut sheet.joints {
        (joint.a, joint.b) = (remap[joint.b], remap[joint.a]);
    }
    let changed = poses(&sheet);
    for (i, &j) in remap.iter().enumerate() {
        check(original[i].at(c), changed[j].at(c));
        check(original[i].normal(), changed[j].normal());
    }
}

#[test]
fn root_basis_is_checked_then_orthogonalized() {
    let mut design = sample("fold.pf");
    let sheet = Arc::get_mut(&mut design[0]).unwrap();
    let top = topology::resolve(sheet).unwrap();
    sheet.pose.origin = [3_000_000, 4_000_000, 5_000_000];
    sheet.pose.x = [0., 1. + 5e-13, 0.];
    sheet.pose.y = [0., 5e-13, 1.];
    let p = solve(sheet, &top).unwrap();
    assert_eq!(p[0].x, [0., 1., 0.]);
    assert_eq!(p[0].y, [0., 0., 1.]);
    check(p[1].at(mm(95, 55)), [-32., 64., 60.]);
    for bad in [[0., 1e-10, 1.], [0., 0., 2.], [0., 0., f64::NAN]] {
        sheet.pose.y = bad;
        assert!(solve(sheet, &top).is_err());
    }
}

// Two paths have identical orientation, but one passes through an offset step.
#[test]
fn closure_rejects_translation_even_at_a_large_world_origin() {
    let rect = |x, y, w, h| -> Region {
        vec![Arc::new(Path {
            start: (x, y),
            closed: true,
            segments: vec![
                Segment::Line((x + w, y)),
                Segment::Line((x + w, y + h)),
                Segment::Line((x, y + h)),
            ],
        })]
    };
    let join = |a, b, angle| Joint {
        a,
        b,
        angle,
        mark: String::new(),
    };
    for h in [1, 2] {
        let mut sheet = Part {
            material: crate::ir::Material::ideal(4),
            faces: vec![
                rect(0, 0, 30, 10),
                rect(0, 10, 10, h),
                rect(20, 10, 10, h),
                rect(0, 10 + h, 30, 10),
            ],
            joints: vec![
                join(0, 1, 60_000_000),
                join(1, 3, -60_000_000),
                join(0, 2, 0),
                join(2, 3, 0),
            ],
            ..Part::default()
        };
        sheet.pose.origin = [i64::MAX; 3];
        let top = topology::resolve(&sheet).unwrap();
        let result = solve(&sheet, &top);
        if h == 1 {
            result.unwrap();
        } else {
            let message = result.unwrap_err();
            assert!(message.contains("0.000002000 mm"), "{message}");
        }
    }
}
