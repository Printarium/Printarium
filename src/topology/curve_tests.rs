use super::*;
use crate::{eval, loader};
use std::path::Path as FilePath;
use std::sync::Arc;

fn sample(file: &str) -> Topology {
    let root = FilePath::new("tests/fixtures");
    let program = loader::load(&root.join(file), Some(root)).unwrap();
    let sheets = eval::evaluate(&program).unwrap();
    resolve(&sheets[0]).unwrap()
}

#[test]
fn hinged_card_keeps_two_analytic_half_circles_and_a_discontinuous_axis() {
    let t = sample("hinge.pf");
    assert_eq!(t.curve_cuts.len(), 2);
    assert_eq!(t.curve_boundaries.len(), 2);
    assert_eq!(
        t.boundaries.iter().filter(|b| b.right.is_none()).count(),
        t.cuts.len()
    );
    assert!(t.curve_cuts.iter().all(|(_, seg)| matches!(
        seg,
        Segment::Arc {
            center: (30_000_000, 15_000_000),
            ccw: false,
            ..
        }
    )));
    let length = |&(a, b): &Edge| (b.0 - a.0).abs() + (b.1 - a.1).abs();
    assert_eq!(t.cuts.iter().map(length).sum::<i64>(), 180_000_000);
    assert_eq!(
        t.axes[0].iter().map(length).collect::<Vec<_>>(),
        [10_000_000, 10_000_000]
    );
    assert_eq!(t.marks.len(), 2);
}

#[test]
fn shelf_tag_keeps_the_hole_as_one_clockwise_circle() {
    let t = sample("tag/tag.pf");
    assert_eq!(t.cuts.len(), 4);
    assert_eq!(
        t.curve_cuts,
        vec![(
            (14_500_000, 80_000_000),
            Segment::Arc {
                center: (12_000_000, 80_000_000),
                to: (14_500_000, 80_000_000),
                ccw: false
            }
        )]
    );
}

#[test]
fn cubic_is_not_replaced_by_its_chord_or_control_box() {
    let curve = Segment::Cubic((32, 24), (0, 24), (0, 16));
    let face = Arc::new(Path {
        start: (0, 0),
        closed: true,
        segments: vec![
            Segment::Line((32, 0)),
            Segment::Line((32, 16)),
            curve.clone(),
        ],
    });
    let t = resolve(&Part {
        faces: vec![vec![face]],
        ..Default::default()
    })
    .unwrap();
    assert_eq!(t.bounds, ((0, 0), (32, 22)));
    assert_eq!(t.curve_cuts, vec![((32, 16), curve)]);
    assert_eq!(t.cuts.len(), 3);
}

#[test]
fn independent_curved_slit_survives_topology_without_chords() {
    let face = Arc::new(Path {
        start: (0, 0),
        closed: true,
        segments: vec![
            Segment::Line((32, 0)),
            Segment::Line((32, 24)),
            Segment::Line((0, 24)),
        ],
    });
    let curve = Segment::Cubic((8, 16), (24, 16), (24, 8));
    let slit = Arc::new(Path {
        start: (8, 8),
        closed: false,
        segments: vec![curve.clone()],
    });
    let mut s = Part {
        faces: vec![vec![face]],
        tracks: vec![("slit".into(), slit)],
        ..Default::default()
    };
    let t = resolve(&s).unwrap();
    assert_eq!(t.curve_cuts, vec![((8, 8), curve)]);
    assert_eq!(t.cuts.len(), 4);
    assert!(t.curve_boundaries.is_empty());
    s.tracks.push(s.tracks[0].clone());
    assert!(resolve(&s).is_err());
}

#[test]
fn a_shared_curve_is_exactly_one_zero_angle_joint() {
    let arc = |ccw: bool| Segment::Arc {
        center: (10, 10),
        to: if ccw { (10, 20) } else { (10, 0) },
        ccw,
    };
    let left = Arc::new(Path {
        start: (0, 0),
        closed: true,
        segments: vec![Segment::Line((10, 0)), arc(true), Segment::Line((0, 20))],
    });
    let right = Arc::new(Path {
        start: (10, 0),
        closed: true,
        segments: vec![
            Segment::Line((30, 0)),
            Segment::Line((30, 20)),
            Segment::Line((10, 20)),
            arc(false),
        ],
    });
    let mut s = Part {
        faces: vec![vec![left], vec![right]],
        material: crate::ir::Material::ideal(1),
        joints: vec![crate::ir::Joint {
            a: 0,
            b: 1,
            angle: 0,
            mark: "crease".into(),
        }],
        ..Default::default()
    };
    let t = resolve(&s).unwrap();
    assert_eq!(t.curve_axes[0], vec![((10, 0), arc(true))]);
    assert_eq!(t.curve_marks, vec![("crease".into(), (10, 0), arc(true))]);
    assert!(t.marks.is_empty() && t.curve_cuts.is_empty());
    s.joints[0].angle = 1;
    assert!(resolve(&s).is_err());
}
