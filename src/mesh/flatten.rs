//! Reserve part of the 5 micrometre allowance for trigonometry and rounding.
//! Exact segment endpoints always come from the analytic topology.
use super::{Edge, MAX_EDGES, Point, cross, sub};
use crate::ir::Segment;
use std::f64::consts::{FRAC_PI_2, TAU};

const ERROR: f64 = 4000.; // nm
type Xy = (f64, f64);

fn check((x, y): Point) -> Result<(), String> {
    // This keeps binary64 sub-nanometre near the geometry and all area
    // calculations (including sums over MAX_EDGES) within signed i128.
    if x.unsigned_abs().max(y.unsigned_abs()) > 1 << 48 {
        return Err("material mesh coordinate exceeds the precision limit".into());
    }
    Ok(())
}
pub(super) fn line(out: &mut Vec<Edge>, (a, b): Edge) -> Result<(), String> {
    check(a)?;
    check(b)?;
    if a == b {
        return Err("curve flattening produced a zero-length edge".into());
    }
    if out.len() >= MAX_EDGES {
        return Err("material mesh exceeds the edge budget".into());
    }
    out.push((a, b));
    Ok(())
}
fn rounded((x, y): Xy) -> Point {
    (x.round_ties_even() as i64, y.round_ties_even() as i64)
}

pub(super) fn segment(out: &mut Vec<Edge>, from: Point, s: &Segment) -> Result<(), String> {
    check(from)?;
    check(s.end())?;
    match *s {
        Segment::Line(to) => line(out, (from, to)),
        Segment::Cubic(a, b, to) => {
            check(a)?;
            check(b)?;
            cubic(out, [from, a, b, to].map(|(x, y)| (x as f64, y as f64)), 0)
        }
        Segment::Arc { center, to, ccw } => {
            check(center)?;
            let a = sub(from, center);
            let b = sub(to, center);
            let r = libm::hypot(a.0 as f64, a.1 as f64);
            let dot = i128::from(a.0) * i128::from(b.0) + i128::from(a.1) * i128::from(b.1);
            let mut sweep = libm::atan2(cross(a, b) as f64, dot as f64);
            if ccw && sweep <= 0. {
                sweep += TAU
            }
            if !ccw && sweep >= 0. {
                sweep -= TAU
            }
            // Sagitta r(1 - cos(theta/2)) <= r theta^2 / 8.
            let parts = (sweep.abs() * libm::sqrt(r / (8. * ERROR)))
                .max(sweep.abs() / FRAC_PI_2)
                .ceil() as usize;
            if parts > MAX_EDGES - out.len() {
                return Err("arc subdivision exceeds the mesh budget".into());
            }
            let n = parts.next_power_of_two();
            let mut prev = from;
            for i in 1..n {
                let (sin, cos) = libm::sincos(sweep * i as f64 / n as f64);
                let v = rounded((
                    center.0 as f64 + a.0 as f64 * cos - a.1 as f64 * sin,
                    center.1 as f64 + a.0 as f64 * sin + a.1 as f64 * cos,
                ));
                line(out, (prev, v))?;
                prev = v;
            }
            line(out, (prev, to))
        }
    }
}

fn cubic(out: &mut Vec<Edge>, [a, b, c, d]: [Xy; 4], depth: u8) -> Result<(), String> {
    // Compare control points to the chord elevated to degree three. Bernstein
    // weights are nonnegative and sum to one, so this bounds the whole curve.
    let deviation =
        |a: Xy, b: Xy, d: Xy| libm::hypot(b.0 - (2. * a.0 + d.0) / 3., b.1 - (2. * a.1 + d.1) / 3.);
    if depth > 0 && deviation(a, b, d).max(deviation(d, c, a)) <= ERROR {
        return line(out, (rounded(a), rounded(d)));
    }
    if depth >= 28 {
        return Err("cubic subdivision exceeds the mesh budget".into());
    }
    let mid = |p: Xy, q: Xy| ((p.0 + q.0) * 0.5, (p.1 + q.1) * 0.5);
    let (ab, bc, cd) = (mid(a, b), mid(b, c), mid(c, d));
    let (u, v) = (mid(ab, bc), mid(bc, cd));
    let m = mid(u, v);
    cubic(out, [a, ab, u, m], depth + 1)?;
    cubic(out, [m, v, cd, d], depth + 1)
}
