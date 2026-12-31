use super::*;
use crate::{eval, loader};
use std::path::Path;

fn sample(file: &str) -> crate::ir::Design {
    let program = loader::load(
        &Path::new("tests/fixtures").join(file),
        Some(Path::new("tests/fixtures")),
    )
    .unwrap();
    eval::evaluate(&program).unwrap()
}

use crate::ir::{Joint, Segment};
use std::{f64::consts::PI, sync::Arc};
const MM: i64 = 1_000_000;
fn mm(x: i64, y: i64) -> Point {
    (x * MM, y * MM)
}
fn path(start: Point, segments: Vec<Segment>, closed: bool) -> Arc<crate::ir::Path> {
    Arc::new(crate::ir::Path {
        start,
        segments,
        closed,
    })
}

fn area(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| mesh.points[i as usize]);
            let twice = cross(sub(b, a), sub(c, a));
            assert!(twice > 0);
            twice
        })
        .sum::<i128>() as f64
        / 2e12
}

#[test]
fn all_sample_faces_recover_the_expected_material_area() {
    for (file, sheet_no, expected) in [
        ("box.pf", 0, 13_350.),
        ("carton/flat.pf", 0, 15_610.),
        ("carton/flat.pf", 1, 140.),
        ("fold.pf", 0, 6_000.),
        ("hinge.pf", 0, 1_800. - 25. * PI),
        ("tag/tag.pf", 0, 4_950. - 6.25 * PI),
    ] {
        let design = sample(file);
        let sheet = &design[sheet_no];
        let topology = topology::resolve(sheet).unwrap();
        let total = (0..sheet.faces.len())
            .map(|i| {
                let mesh = triangulate_with(sheet, &topology, i).unwrap();
                area(&mesh)
            })
            .sum::<f64>();
        assert!(
            (total - expected).abs() < 0.05,
            "{file}: {total} != {expected}"
        );
    }
}

#[test]
fn no_triangle_intrudes_into_the_two_holes_beyond_tolerance() {
    for (file, center, radius) in [
        ("hinge.pf", mm(30, 15), 5. * MM as f64),
        ("tag/tag.pf", mm(12, 80), 2.5 * MM as f64),
    ] {
        let sheet = &sample(file)[0];
        for i in 0..sheet.faces.len() {
            let mesh = triangulate(sheet, i).unwrap();
            for tri in &mesh.triangles {
                let p = tri.map(|id| sub(mesh.points[id as usize], center));
                let mut outside = false;
                for k in 0..3 {
                    let (a, b) = (p[k], p[(k + 1) % 3]);
                    outside |= cross(a, b) < 0;
                    let (dx, dy) = sub(b, a);
                    let (x, y) = (a.0 as f64, a.1 as f64);
                    let (u, v) = (dx as f64, dy as f64);
                    let t = (-(x * u + y * v) / (u * u + v * v)).clamp(0., 1.);
                    assert!(libm::hypot(x + t * u, y + t * v) >= radius - 5000.);
                }
                assert!(outside, "{file}: hole center covered");
            }
        }
    }
}

#[test]
fn a_shared_arc_has_identical_samples_on_both_faces() {
    use Segment::Line;
    let arc = |to, ccw| Segment::Arc {
        center: mm(10, 10),
        to,
        ccw,
    };
    let left = path(
        mm(0, 0),
        vec![Line(mm(10, 0)), arc(mm(10, 20), true), Line(mm(0, 20))],
        true,
    );
    let right = path(
        mm(10, 0),
        vec![
            Line(mm(30, 0)),
            Line(mm(30, 20)),
            Line(mm(10, 20)),
            arc(mm(10, 0), false),
        ],
        true,
    );
    let sheet = Part {
        faces: vec![vec![left], vec![right]],
        material: crate::ir::Material::ideal(1),
        joints: vec![Joint {
            a: 0,
            b: 1,
            angle: 0,
            mark: String::new(),
        }],
        ..Part::default()
    };
    let a = triangulate(&sheet, 0).unwrap();
    let b = triangulate(&sheet, 1).unwrap();
    assert!((area(&a) + area(&b) - 600.).abs() < 1e-9);
    let shared = |m: &Mesh| {
        m.points
            .iter()
            .copied()
            .filter(|p| (10 * MM..=20 * MM).contains(&p.0))
            .collect::<BTreeSet<_>>()
    };
    assert!(shared(&a).len() > 32);
    assert_eq!(shared(&a), shared(&b));
}

fn card() -> Part {
    use Segment::Line;
    let outline = path(
        mm(0, 0),
        vec![Line(mm(20, 0)), Line(mm(20, 20)), Line(mm(0, 20))],
        true,
    );
    Part {
        faces: vec![vec![outline]],
        ..Part::default()
    }
}
#[test]
fn slit_tips_and_intersecting_banks_keep_distinct_indices() {
    let mut sheet = card();
    for (a, b) in [(mm(0, 10), mm(16, 10)), (mm(7, 4), mm(7, 18))] {
        sheet
            .tracks
            .push(("slit".into(), path(a, vec![Segment::Line(b)], false)));
    }
    let m = triangulate(&sheet, 0).unwrap();
    assert_eq!(area(&m), 400.);
    let count = |p: Point| m.points.iter().filter(|&&v| v == p).count();
    assert_eq!(count(mm(0, 10)), 2);
    assert_eq!(count(mm(16, 10)), 1);
    assert_eq!(count(mm(7, 10)), 4);
}
#[test]
fn cubic_slit_is_an_open_seam_not_a_hole() {
    let mut sheet = card();
    sheet.tracks.push((
        "slit".into(),
        path(
            mm(4, 7),
            vec![Segment::Cubic(mm(4, 15), mm(16, 15), mm(16, 7))],
            false,
        ),
    ));
    let m = triangulate(&sheet, 0).unwrap();
    assert_eq!(area(&m), 400.);
    assert!(m.points.len() > 50);
    assert_eq!(m.points.iter().filter(|&&p| p == mm(10, 13)).count(), 2);
}
#[test]
fn refuses_unrepresentable_seams() {
    let mut sheet = card();
    sheet.tracks.push((
        "slit".into(),
        path((2, 2), vec![Segment::Line((5, 4))], false),
    ));
    assert!(triangulate(&sheet, 0).unwrap_err().contains("slit"));
    assert!(triangulate(&sheet, 1).is_err());
    sheet.tracks.clear();
    for (a, b) in [((1, 3), (9, 3)), ((4, 2), (5, 4))] {
        sheet
            .tracks
            .push(("slit".into(), path(a, vec![Segment::Line(b)], false)));
    }
    assert!(
        triangulate(&sheet, 0)
            .unwrap_err()
            .contains("intersection falls off the nanometer grid")
    );
}

#[test]
fn t_junction_on_a_common_edge_is_preserved() {
    use Segment::Line;
    let mut sheet = card();
    sheet.faces.push(vec![path(
        mm(20, 3),
        vec![Line(mm(30, 3)), Line(mm(30, 11)), Line(mm(20, 11))],
        true,
    )]);
    sheet.joints.push(Joint {
        a: 0,
        b: 1,
        angle: 90_000_000,
        mark: String::new(),
    });
    sheet.material.widths.push(0);
    let top = topology::resolve(&sheet).unwrap();
    for (i, expected) in [(0, 400.), (1, 80.)] {
        let mesh = triangulate_with(&sheet, &top, i).unwrap();
        assert_eq!(area(&mesh), expected);
        assert!(mesh.points.contains(&mm(20, 3)) && mesh.points.contains(&mm(20, 11)));
    }
}
