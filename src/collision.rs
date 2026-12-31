//! Intersections in the sampled material, before rounding vertices for GLB.
use crate::{
    ir::{Axis, Part, cross, dot, sub},
    surface::Surface,
};
use std::sync::Arc;

const EPS: f64 = 1e-6; // mm
const BUDGET: &str = "static collision check exceeds its budget";
type Vertices = [Axis; 6];

struct Prism {
    owner: (usize, usize),
    points: Vertices,
    lo: Axis,
    hi: Axis,
}

impl Prism {
    fn new(
        owner: (usize, usize),
        surface: &Surface,
        tri: [u32; 3],
        half: f64,
    ) -> Result<Self, String> {
        let mut points = [[0.; 3]; 6];
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for (i, vertex) in tri.into_iter().enumerate() {
            let v = vertex as usize;
            let c = surface
                .centers
                .get(v)
                .ok_or("material mesh vertex index out of bounds")?;
            let n = surface
                .normals
                .get(v)
                .ok_or("material mesh normal index out of bounds")?;
            for d in 0..3 {
                let delta = half * n[d];
                points[i][d] = c[d] + delta;
                points[i + 3][d] = c[d] - delta;
                lo[d] = lo[d].min(c[d] - delta.abs());
                hi[d] = hi[d].max(c[d] + delta.abs());
            }
        }
        if points.iter().flatten().any(|x| !x.is_finite()) {
            return Err("material mesh coordinate out of range".into());
        }
        Ok(Self {
            owner,
            points,
            lo,
            hi,
        })
    }
}

fn interval(points: &Vertices, axis: Axis) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &p in points {
        let x = dot(p, axis);
        lo = lo.min(x);
        hi = hi.max(x);
    }
    (lo, hi)
}

// Include the boundary when subtracting two rounded coordinates gives a
// value a few ulps above one nanometre.
fn apart(hi: f64, lo: f64, tolerance: f64) -> bool {
    hi - lo <= tolerance + 8. * f64::EPSILON * hi.abs().max(lo.abs())
}

fn penetrates(a: &Vertices, b: &Vertices) -> bool {
    // Translate before projecting so a distant world origin does not dominate small gaps.
    let origin = a[0];
    let a = a.map(|p| sub(p, origin));
    let b = b.map(|p| sub(p, origin));
    let separates = |axis: Axis| {
        let norm2 = dot(axis, axis);
        if norm2 == 0. {
            return false;
        }
        let (lo, hi) = interval(&a, axis);
        let (min, max) = interval(&b, axis);
        let tolerance = EPS * libm::sqrt(norm2);
        apart(hi, min, tolerance) || apart(max, lo, tolerance)
    };
    // At a bend the side quads need not be planar. For the convex hull of
    // six points all possible facet normals come from triples, and every
    // edge is one of the 15 chords. Extra test axes are harmless.
    let mut edges = [[[0.; 3]; 15]; 2];
    for (p, chords) in [a, b].iter().zip(&mut edges) {
        let mut count = 0;
        for i in 0..6 {
            for j in i + 1..6 {
                let edge = sub(p[j], p[i]);
                chords[count] = edge;
                count += 1;
                for &q in &p[j + 1..] {
                    if separates(cross(edge, sub(q, p[i]))) {
                        return false;
                    }
                }
            }
        }
    }
    for e in edges[0] {
        for f in edges[1] {
            if separates(cross(e, f)) {
                return false;
            }
        }
    }
    true
}

// Prefer an axis on which boxes cover the smallest fraction of the model.
fn sweep_axis(prisms: &[Prism]) -> usize {
    let coverage = |d: usize| {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        let mut length = 0.;
        for p in prisms {
            lo = lo.min(p.lo[d]);
            hi = hi.max(p.hi[d]);
            length += p.hi[d] - p.lo[d];
        }
        length / (hi - lo).max(EPS)
    };
    let scores = [coverage(0), coverage(1), coverage(2)];
    (0..3)
        .min_by(|&i, &j| scores[i].total_cmp(&scores[j]))
        .unwrap()
}

pub(crate) fn validate(design: &[Arc<Part>], surfaces: &[Vec<Surface>]) -> Result<(), String> {
    if design.len() != surfaces.len() {
        return Err("sheet and mesh counts differ in the assembly".into());
    }
    let thick = design
        .iter()
        .zip(surfaces)
        .enumerate()
        .filter(|(_, (item, _))| item.material.thickness > 0);
    let faces = thick.clone().flat_map(|(_, (_, faces))| faces);
    if faces.clone().nth(1).is_none() {
        return Ok(());
    }
    let count: usize = faces.map(|s| s.triangles.len()).sum();
    if count > 524_288 {
        return Err(BUDGET.into());
    }
    let mut prisms = Vec::with_capacity(count);
    for (sheet, (item, faces)) in thick {
        let half = item.material.thickness as f64 / 2e6;
        for (face, s) in faces.iter().enumerate() {
            for &tri in &s.triangles {
                prisms.push(Prism::new((sheet, face), s, tri, half)?);
            }
        }
    }
    let axis = sweep_axis(&prisms);
    prisms.sort_unstable_by(|a, b| a.lo[axis].total_cmp(&b.lo[axis]));
    let mut boxes = 8_000_000usize;
    let mut pairs = 200_000usize;
    for (i, a) in prisms.iter().enumerate() {
        for b in &prisms[i + 1..] {
            if apart(a.hi[axis], b.lo[axis], EPS) {
                break;
            }
            boxes = boxes.checked_sub(1).ok_or(BUDGET)?;
            if a.owner == b.owner
                || (0..3).any(|d| apart(a.hi[d], b.lo[d], EPS) || apart(b.hi[d], a.lo[d], EPS))
            {
                continue;
            }
            pairs = pairs.checked_sub(1).ok_or(BUDGET)?;
            if penetrates(&a.points, &b.points) {
                let (s, f) = a.owner.min(b.owner);
                let (t, g) = a.owner.max(b.owner);
                return Err(format!(
                    "sheet {s} face {f} and sheet {t} face {g} intersect"
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::Material;

    fn sheet(thickness: i64) -> Arc<Part> {
        Arc::new(Part {
            material: Material {
                thickness,
                ..Default::default()
            },
            ..Default::default()
        })
    }

    fn face(centers: [Axis; 3], normal: Axis) -> Surface {
        Surface {
            centers: centers.into(),
            normals: vec![normal; 3],
            triangles: vec![[0, 1, 2]],
            points: vec![],
            walls: vec![],
        }
    }

    const Z: Axis = [0., 0., 1.];
    fn flat(z: f64) -> Surface {
        face([[0., 0., z], [4., 0., z], [0., 4., z]], Z)
    }

    #[test]
    fn surface_contact_and_tolerance_allow_no_deep_penetration() {
        let check = |z| validate(&[sheet(1_000_000)], &[vec![flat(0.), flat(z)]]);
        check(1.).unwrap();
        check(1. - 0.5 * EPS).unwrap();
        check(1. - EPS).unwrap();
        let d = check(1. - 2. * EPS).unwrap_err();
        assert!(
            d.contains("sheet 0 face 0") && d.contains("sheet 0 face 1") && d.contains("intersect")
        );
    }

    #[test]
    fn diagonal_shared_edge_has_overlapping_bounding_boxes() {
        let check = |d| {
            let other = face([[4., 4., 0.], [d, 4., 0.], [4., d, 0.]], Z);
            validate(&[sheet(1_000_000)], &[vec![flat(0.), other]])
        };
        check(0.).unwrap();
        check(0.25).unwrap();
        assert!(check(-0.25).is_err());
    }

    #[test]
    fn skew_edges_separate_on_their_cross_product() {
        // The horizontal prism obeys x+y+z <= 4.5. The vertical prism
        // requires x >= 1.5 and y+z >= d. Their face projections overlap.
        let check = |d| {
            let other = face([[2., 0., d], [2., d, 0.], [2., d, d]], [1., 0., 0.]);
            validate(&[sheet(1_000_000)], &[vec![flat(0.), other]])
        };
        check(3.5).unwrap();
        check(3.).unwrap();
        assert!(check(2.75).is_err());
    }

    #[test]
    fn containment_across_sheets_counts_but_an_ideal_sheet_has_no_volume() {
        let small = face([[1., 1., 0.], [2., 1., 0.], [1., 2., 0.]], Z);
        let surfaces = [vec![flat(0.)], vec![small]];
        let check = |t| validate(&[sheet(1_000_000), sheet(t)], &surfaces);
        check(0).unwrap();
        let d = check(100_000).unwrap_err();
        assert!(d.contains("sheet 0 face 0") && d.contains("sheet 1 face 0"));
    }
}
