use super::*;
use crate::ir::{Joint, Region};
use std::sync::Arc;

fn path(points: &[Point], closed: bool) -> Arc<Path> {
    Arc::new(Path {
        start: points[0],
        segments: points[1..].iter().copied().map(Segment::Line).collect(),
        closed,
    })
}
fn rect(x: i64, y: i64, w: i64, h: i64) -> Region {
    vec![path(
        &[(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
        true,
    )]
}
fn join(a: usize, b: usize) -> Joint {
    Joint {
        a,
        b,
        angle: 90_000_000,
        mark: "crease".into(),
    }
}
fn sheet(faces: Vec<Region>, joints: Vec<Joint>) -> Part {
    Part {
        faces,
        material: crate::ir::Material::ideal(joints.len()),
        joints,
        ..Default::default()
    }
}
#[test]
fn an_ideal_hinge_still_needs_one_explicit_width() {
    let mut s = sheet(
        vec![rect(0, 0, 10, 10), rect(10, 0, 10, 10)],
        vec![join(0, 1)],
    );
    let top = resolve(&s).unwrap();
    for bad in [vec![], vec![0, 0], vec![-1]] {
        s.material.widths = bad;
        assert!(resolve(&s).unwrap_err().contains("bend width"));
    }
    s.material.widths.clear();
    assert!(crate::pose::solve(&s, &top).is_err());
    assert!(crate::mesh::triangulate_with(&s, &top, 0).is_err());
}
fn length(edges: &[Edge]) -> i64 {
    edges
        .iter()
        .map(|&(a, b)| (b.0 - a.0).abs() + (b.1 - a.1).abs())
        .sum()
}
#[test]
fn folded_card_reversed_winding_and_axis_direction() {
    let reversed = vec![path(&[(0, 0), (0, 60), (60, 60), (60, 0), (0, 0)], true)];
    let mut s = sheet(vec![reversed, rect(60, 0, 40, 60)], vec![join(0, 1)]);
    let card = resolve(&s).unwrap();
    assert_eq!(card.bounds, ((0, 0), (100, 60)));
    assert_eq!(length(&card.cuts), 320);
    assert_eq!(card.axes[0], [((60, 0), (60, 60))]);
    s.joints[0] = join(1, 0);
    let swapped = resolve(&s).unwrap();
    assert_eq!(swapped.axes[0], [((60, 60), (60, 0))]);
    assert_eq!(swapped.cuts, card.cuts);
}
#[test]
fn six_faces_have_five_axes_and_no_internal_cuts() {
    let s = sheet(
        vec![
            rect(0, 0, 100, 45),
            rect(-15, 0, 15, 45),
            rect(100, 0, 15, 45),
            rect(0, -15, 100, 15),
            rect(0, 45, 100, 15),
            rect(0, 60, 100, 45),
        ],
        vec![join(0, 1), join(0, 2), join(0, 3), join(0, 4), join(4, 5)],
    );
    let t = resolve(&s).unwrap();
    assert_eq!(t.bounds, ((-15, -15), (115, 105)));
    assert_eq!(length(&t.cuts), 500);
    assert_eq!(t.axes.iter().map(|e| length(e)).sum::<i64>(), 390);
}
#[test]
fn partial_edge_and_unjoined_shared_cut() {
    let s = sheet(
        vec![
            rect(0, 0, 30, 20),
            rect(30, 0, 10, 10),
            rect(30, 10, 10, 10),
        ],
        vec![join(0, 1), join(0, 2)],
    );
    let t = resolve(&s).unwrap();
    assert_eq!(length(&t.cuts), 130);
    assert_eq!(
        t.axes,
        vec![vec![((30, 0), (30, 10))], vec![((30, 10), (30, 20))]]
    );
    assert_eq!(
        t.cuts
            .iter()
            .filter(|(a, b)| a.1 == 10 && b.1 == 10)
            .count(),
        1
    );
}
#[test]
fn joints_require_distinct_connected_neighbours() {
    for (x, y) in [(11, 0), (10, 10), (9, 0), (2, 2)] {
        assert!(
            resolve(&sheet(
                vec![rect(0, 0, 10, 10), rect(x, y, 5, 5)],
                vec![join(0, 1)]
            ))
            .is_err()
        );
    }
    for joints in [
        vec![],
        vec![join(0, 1), join(1, 0)],
        vec![join(0, 2)],
        vec![join(0, 0)],
    ] {
        assert!(
            resolve(&sheet(
                vec![rect(0, 0, 10, 10), rect(10, 0, 10, 10)],
                joints
            ))
            .is_err()
        );
    }
}
#[test]
fn partial_notch_keeps_two_separate_axes() {
    let a = vec![path(
        &[
            (0, 0),
            (10, 0),
            (10, 10),
            (8, 10),
            (8, 20),
            (10, 20),
            (10, 30),
            (0, 30),
        ],
        true,
    )];
    let s = sheet(vec![a, rect(10, 0, 10, 30)], vec![join(0, 1)]);
    let t = resolve(&s).unwrap();
    assert_eq!(t.axes[0], [((10, 0), (10, 10)), ((10, 20), (10, 30))]);
    assert_eq!(t.marks.len(), 2);
}
#[test]
fn strict_holes_and_non_collinear_axes() {
    let mut face = rect(0, 0, 20, 20);
    face.extend(rect(5, 5, 10, 10));
    let t = resolve(&sheet(vec![face.clone()], vec![])).unwrap();
    assert_eq!(length(&t.cuts), 120);
    for hole in [
        rect(7, 7, 4, 4),
        rect(15, 8, 3, 3),
        rect(1, 19, 2, 10),
        rect(22, 22, 1, 1),
    ] {
        let mut bad = face.clone();
        bad.extend(hole);
        assert!(resolve(&sheet(vec![bad], vec![])).is_err());
    }
    let mut s = sheet(vec![face, rect(5, 5, 10, 10)], vec![join(0, 1)]);
    assert!(resolve(&s).unwrap_err().contains("collinear"));
    s.joints[0].angle = 0;
    s.joints[0].mark.clear();
    assert_eq!(length(&resolve(&s).unwrap().cuts), 80);
}
#[test]
fn reject_open_degenerate_and_self_intersecting_contours() {
    for ring in [
        path(&[(0, 0), (1, 0), (0, 1)], false),
        path(&[(0, 0), (0, 1), (0, 2)], true),
        path(&[(0, 0), (8, 0), (0, 10), (6, 10)], true),
        path(&[(0, 0), (6, 0), (3, 0), (0, 2)], true),
    ] {
        assert!(resolve(&sheet(vec![vec![ring]], vec![])).is_err());
    }
}
#[test]
fn exact_at_extreme_integer_coordinates() {
    let (a, b) = (i64::MIN, i64::MAX);
    let outline = path(&[(a, a), (b, a), (b, b), (a, b)], true);
    assert_eq!(
        resolve(&sheet(vec![vec![outline]], vec![]))
            .unwrap()
            .cuts
            .len(),
        4
    );
}
#[test]
fn slit_union_checks_boundary_and_closed_cycles() {
    let mut s = sheet(vec![rect(0, 0, 20, 20)], vec![]);
    let slit = |v: &[Point]| ("slit".into(), path(v, false));
    s.tracks.push(slit(&[(5, 5), (15, 5), (15, 15)]));
    assert_eq!(length(&resolve(&s).unwrap().cuts), 100);
    for extra in [
        slit(&[(15, 15), (5, 15), (5, 5)]),
        s.tracks[0].clone(),
        slit(&[(0, 10), (20, 10)]),
        slit(&[(0, 0), (0, 3)]),
    ] {
        s.tracks.push(extra);
        assert!(resolve(&s).is_err());
        s.tracks.pop();
    }
    s.tracks = vec![
        slit(&[(1, 1), (18, 18)]),
        slit(&[(1, 18), (18, 1)]),
        slit(&[(1, 9), (18, 10)]),
    ];
    assert_eq!(resolve(&s).unwrap().cuts.len(), 7);
}
