//! Directed checks between the flat parts of two finished faces.
use crate::{
    ir::{Axis, Check, Part, dot, sub},
    mesh,
    pose::Pose,
    surface::Surface,
    topology::Topology,
};
use std::sync::Arc;

const MM_TOLERANCE: f64 = 1e-6;
type P = [f64; 2];
type Triangle = [P; 3];

fn side(a: P, b: P, p: P) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

// Twice the intersection area. Clip the subject by the three left
// half-planes of a CCW triangle. An edge or a point alone has zero area.
fn overlap(subject: Triangle, clip: Triangle) -> f64 {
    let mut polygon = [[0.; 2]; 9];
    let mut next = polygon;
    polygon[..3].copy_from_slice(&subject);
    let mut len = 3;
    for i in 0..3 {
        let (a, b) = (clip[i], clip[(i + 1) % 3]);
        let mut p = polygon[len - 1];
        let mut d = side(a, b, p);
        let mut count = 0;
        for &q in &polygon[..len] {
            let e = side(a, b, q);
            if (d < 0. && e > 0.) || (d > 0. && e < 0.) {
                let t = d / (d - e);
                next[count] = std::array::from_fn(|j| p[j] + t * (q[j] - p[j]));
                count += 1;
            }
            if e >= 0. {
                next[count] = q;
                count += 1;
            }
            p = q;
            d = e;
        }
        if count < 3 {
            return 0.;
        }
        std::mem::swap(&mut polygon, &mut next);
        len = count;
    }
    polygon[1..len]
        .windows(2)
        .map(|w| side(polygon[0], w[0], w[1]))
        .sum::<f64>()
        .abs()
}

fn aligned(a: Axis, b: Axis) -> bool {
    a.into_iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-12)
}

struct Face<'a> {
    pose: &'a Pose,
    surface: &'a Surface,
    half: f64,
}

impl Face<'_> {
    fn plane_point(&self) -> Axis {
        self.pose.at(self.surface.points[0])
    }

    fn flat(&self, project: impl Fn(Axis) -> P) -> Vec<Triangle> {
        let n = self.pose.normal();
        let data = self.surface;
        data.triangles
            .iter()
            .filter(|t| t.iter().all(|&i| aligned(data.normals[i as usize], n)))
            .map(|t| t.map(|i| project(data.centers[i as usize])))
            .collect()
    }
}

// Common orthographic projection. Drop the largest normal component
// after removing depth, with a consistent winding on both sides.
fn projection(n: Axis, origin: Axis) -> impl Fn(Axis) -> P + Copy {
    let k = (0..3)
        .max_by(|&i, &j| n[i].abs().total_cmp(&n[j].abs()))
        .unwrap();
    let (i, j) = ((k + 1) % 3, (k + 2) % 3);
    move |p| {
        let d = sub(p, origin);
        let depth = dot(d, n);
        [d[i] - depth * n[i], (d[j] - depth * n[j]) * n[k].signum()]
    }
}

fn pair(inner: Face<'_>, outer: Face<'_>, check: &Check, budget: &mut usize) -> Result<(), String> {
    let (distance, minimum) = match check {
        Check::Gap { clearance, .. } => (*clearance, true),
        Check::Bond { separation, .. } | Check::Contact { separation, .. } => (*separation, false),
    };
    if distance < 0 {
        return Err("required clearance must be nonnegative".into());
    }
    let normal = inner.pose.normal();
    if !aligned(normal, outer.pose.normal()) {
        return Err("front normals must point in the same direction".into());
    }
    let (a, b) = (inner.plane_point(), outer.plane_point());
    let actual = dot(sub(b, a), normal) - inner.half - outer.half;
    let wanted = distance as f64 / 1e6;
    // An inclusive 1 nm boundary can round outward after subtracting two
    // half-thicknesses. Account for arithmetic roundoff at this scale.
    let tol = MM_TOLERANCE + 16. * f64::EPSILON * (1. + inner.half + outer.half + wanted);
    let error = actual - wanted;
    if !error.is_finite() || error < -tol || (!minimum && error > tol) {
        let rule = if minimum {
            "expected at least"
        } else {
            "expected"
        };
        return Err(format!(
            "clearance is {actual:.9} mm, {rule} {wanted:.9} mm"
        ));
    }

    *budget = budget
        .checked_sub(inner.surface.triangles.len() + outer.surface.triangles.len())
        .ok_or("assembly projection check exceeds its budget")?;
    let project = projection(normal, a);
    let left = inner.flat(project);
    let right = outer.flat(project);
    let mut measure = |t, u| {
        *budget = budget
            .checked_sub(1)
            .ok_or("assembly projection check exceeds its budget")?;
        Ok::<_, String>(overlap(t, u))
    };
    if let Check::Bond { region, .. } = check {
        let glue = mesh::triangulate(
            &Part {
                faces: vec![region.clone()],
                ..Part::default()
            },
            0,
        )
        .map_err(|e| format!("invalid glue region: {e}"))?;

        // The triangles on one flat face are disjoint. Summing intersection
        // areas detects even holes strictly inside a glue triangle.
        for tri in glue.triangles {
            let t = tri.map(|i| project(inner.pose.at(glue.points[i as usize])));
            let area = side(t[0], t[1], t[2]);
            for (name, material) in [("inner", &left), ("outer", &right)] {
                let mut covered = 0.;
                for &u in material {
                    covered += measure(t, u)?;
                }
                if area <= 0. || (area - covered).abs() > area * 1e-11 {
                    return Err(format!(
                        "flat part of the {name} layer does not cover the entire glue region"
                    ));
                }
            }
        }
        return Ok(());
    }

    for t in left {
        for &u in &right {
            if measure(t, u)? > MM_TOLERANCE * MM_TOLERANCE {
                return Ok(());
            }
        }
    }
    Err("projections of the flat regions have no overlap of positive area".into())
}

pub fn validate(
    design: &[Arc<Part>],
    geometry: &[(Topology, Vec<Pose>)],
    surfaces: &[Vec<Surface>],
) -> Result<(), String> {
    let mut budget = 16_000_000;
    let face = |(s, f): (usize, usize)| -> Result<Face<'_>, String> {
        let item = design.get(s).ok_or("invalid sheet index")?;
        let pose = geometry[s].1.get(f).ok_or("invalid face index")?;
        Ok(Face {
            pose,
            surface: &surfaces[s][f],
            half: item.material.thickness as f64 / 2e6,
        })
    };
    for (s, item) in design.iter().enumerate() {
        for check in &item.checks {
            let (name, inside, outside) = match *check {
                Check::Gap { inner, outer, .. } => ("gap", (s, inner), (s, outer)),
                Check::Bond { inner, outer, .. } => ("bond", (s, inner), (s, outer)),
                Check::Contact { face, other, .. } => ("contact", other, (s, face)),
            };
            let result = (|| {
                if matches!(check, Check::Contact { .. }) && inside.0 == outside.0 {
                    return Err("contact requires a different sheet".into());
                }
                if inside == outside {
                    return Err("choose two distinct faces".into());
                }
                pair(face(inside)?, face(outside)?, check, &mut budget)
            })();
            result.map_err(|e| {
                format!(
                    "fit.{name} between sheet {} face {} (front) and sheet {} face {} (back): {e}",
                    inside.0, inside.1, outside.0, outside.1
                )
            })?;
        }
    }
    Ok(())
}
