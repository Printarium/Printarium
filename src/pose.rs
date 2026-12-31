//! Rigid frames joined by circular material bands or ideal hinges.
use crate::form::{bend_fits, radians};
use crate::ir::{Axis, Part, Point, cross, dot, sub};
use crate::topology::{Edge, Topology};

#[cfg(test)]
mod tests;

fn add(a: Axis, b: Axis) -> Axis {
    std::array::from_fn(|i| a[i] + b[i])
}
fn scale(k: f64, a: Axis) -> Axis {
    a.map(|v| k * v)
}
fn norm(v: Axis) -> f64 {
    libm::sqrt(dot(v, v))
}
fn unit(v: Axis) -> Axis {
    scale(1. / norm(v), v)
}
fn orthogonal(x: Axis, y: Axis) -> (Axis, Axis) {
    let x = unit(x);
    (x, unit(sub(y, scale(dot(x, y), x))))
}

// Reduce in integer microdegrees before converting. Exact quarter turns
// avoid accumulating spurious offsets on chains of rectangular panels.
fn sincos(angle: i64) -> (f64, f64) {
    let reduced = angle.rem_euclid(360_000_000);
    let quadrant = (reduced + 45_000_000) / 90_000_000;
    let small = (reduced - quadrant * 90_000_000) as f64 / 1e6;
    let (s, c) = libm::sincos(small.to_radians());
    match quadrant {
        1 => (c, -s),
        2 => (-s, -c),
        3 => (-c, s),
        _ => (s, c),
    }
}

/// Rigid extension of the planar part of a face, anchored near its incoming axis.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    anchor: Point,
    position: Axis,
    x: Axis,
    y: Axis,
}

impl Pose {
    fn vector(&self, from: Point, to: Point) -> Axis {
        let dx = (i128::from(to.0) - i128::from(from.0)) as f64 / 1e6;
        let dy = (i128::from(to.1) - i128::from(from.1)) as f64 / 1e6;
        add(scale(dx, self.x), scale(dy, self.y))
    }

    /// Map a point on the planar mid-surface from unfolded nm to world mm.
    pub fn at(&self, p: Point) -> Axis {
        add(self.position, self.vector(self.anchor, p))
    }

    /// Outward unit normal on the printed front of the face.
    pub fn normal(&self) -> Axis {
        unit(cross(self.x, self.y))
    }

    /// Displacement relative to the straight material, and front normal,
    /// after travelling s mm from this face's tangent by an angle phi.
    fn arc(&self, outward: Axis, s: f64, phi: f64) -> (Axis, Axis) {
        let n = self.normal();
        if phi == 0. {
            return ([0.; 3], n);
        }
        let (sin, cos) = libm::sincos(phi);
        let rise = -2. * libm::sin(phi * 0.5).powi(2) / phi;
        (
            add(scale(s * (sin / phi - 1.), outward), scale(s * rise, n)),
            add(scale(cos, n), scale(sin, outward)),
        )
    }

    pub(crate) fn sample(&self, p: Point, edge: Edge, s: f64, phi: f64) -> (Axis, Axis) {
        let outward = cross(unit(self.vector(edge.0, edge.1)), self.normal());
        let (delta, normal) = self.arc(outward, s, phi);
        (add(self.at(p), delta), normal)
    }

    fn fold(&self, hinge: &Hinge, from: usize) -> Self {
        let Some((a, b)) = hinge.axis else {
            return *self;
        };
        let axis = unit(if from == hinge.first {
            self.vector(a, b)
        } else {
            self.vector(b, a)
        });
        let (sin, cos) = sincos(hinge.angle);
        let rotate = |v| {
            add(
                add(scale(cos, v), scale(sin, cross(axis, v))),
                scale((1. - cos) * dot(axis, v), axis),
            )
        };
        let (x, y) = orthogonal(rotate(self.x), rotate(self.y));
        // Move to the far tangent, then backtrack half a width in the rotated
        // frame. Either incident face can serve as the starting face.
        let mut position = self.at(hinge.probe);
        if hinge.width > 0. {
            let u = cross(axis, self.normal());
            let (delta, _) = self.arc(u, hinge.width, radians(hinge.angle));
            let back = sub(u, rotate(u));
            position = add(position, add(delta, scale(0.5 * hinge.width, back)));
        }
        Self {
            anchor: hinge.probe,
            position,
            x,
            y,
        }
    }

    fn residual(&self, other: &Self, p: Point) -> (f64, f64) {
        let (z, w) = (self.normal(), other.normal());
        // Skew and trace give 2 sin(theta) and 2 cos(theta). Unlike acos
        // of the trace alone, atan2 resolves small errors and half turns.
        let skew = add(
            add(cross(self.x, other.x), cross(self.y, other.y)),
            cross(z, w),
        );
        let trace = dot(self.x, other.x) + dot(self.y, other.y) + dot(z, w);
        let degrees = libm::atan2(norm(skew), trace - 1.).to_degrees();
        let distance = norm(sub(self.at(p), other.at(p)));
        (degrees, distance)
    }
}

struct Hinge {
    first: usize,
    angle: i64,
    width: f64,
    axis: Option<Edge>,
    probe: Point,
}

fn route(mut face: usize, parent: &[usize]) -> String {
    let mut indices = vec![face.to_string()];
    while face != 0 {
        face = parent[face];
        indices.push(face.to_string());
    }
    indices.reverse();
    indices.join("→")
}

/// The topology must have been resolved from this sheet, in joint order.
/// Flat outputs never need this step.
pub fn solve(sheet: &Part, top: &Topology) -> Result<Vec<Pose>, String> {
    let n = sheet.faces.len();
    top.check_shape(sheet)?;
    sheet.pose.validate_axes()?;
    let (x, y) = orthogonal(sheet.pose.x, sheet.pose.y);
    let hinge = |id: usize| -> Result<Hinge, String> {
        let joint = &sheet.joints[id];
        let (a, b) = (joint.a, joint.b);
        if top.neighbours.get(a).and_then(|edges| edges.get(&b)) != Some(&id) {
            return Err(format!("joint {id} has an invalid face index"));
        }
        let lines = &top.axes[id];
        let curves = &top.curve_axes[id];
        let probe = lines
            .iter()
            .map(|&(a, b)| a.min(b))
            .chain(curves.iter().map(|(a, s)| (*a).min(s.end())))
            .min()
            .ok_or("joint has no shared edge")?;
        let angle = sheet.angle(id);
        let width = sheet.material.widths[id];
        if !bend_fits(width, angle, sheet.material.thickness) {
            return Err(format!(
                "joint {id} requires a positive inner radius and a bend angle of at most 180° in this pose"
            ));
        }
        let axis = if angle == 0 {
            None
        } else {
            let &(p, q) = lines
                .first()
                .ok_or("nonzero fold angle has no straight axis")?;
            if p == q || !curves.is_empty() {
                return Err(
                    "a nonzero fold angle requires a straight axis of positive length".into(),
                );
            }
            Some((p, q))
        };
        Ok(Hinge {
            first: a,
            angle,
            width: width as f64 / 1e6,
            axis,
            probe,
        })
    };

    // Solve near the material first. A remote sheet origin must not mask
    // nanometre-scale loop errors when two coordinates are subtracted.
    let root = Pose {
        anchor: top.bounds.0,
        position: [0.; 3],
        x,
        y,
    };
    let mut poses = vec![root; n];
    for &(a, b, id) in &top.tree {
        poses[b] = poses[a].fold(&hinge(id)?, a);
    }
    for &(a, b, id) in &top.cycles {
        let h = hinge(id)?;
        let predicted = poses[a].fold(&h, a);
        let (angle, distance) = poses[b].residual(&predicted, h.probe);
        if angle > 1e-6 || distance > 1e-6 {
            return Err(format!(
                "loop closure failed for paths {} and {}→{b}: rotation error {angle:.9}°, displacement {distance:.9} mm at shared endpoint ({}, {})",
                route(b, &top.parent),
                route(a, &top.parent),
                h.probe.0 as f64 / 1e6,
                h.probe.1 as f64 / 1e6,
            ));
        }
    }
    let offset = add(
        sheet.pose.origin.map(|v| v as f64 / 1e6),
        root.vector((0, 0), root.anchor),
    );
    for pose in &mut poses {
        pose.position = add(pose.position, offset);
    }
    Ok(poses)
}
