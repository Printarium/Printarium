//! Local coverage probes only. Source paths and sheet topology stay untouched.
use super::Result;
use crate::ir::{Matrix, Path, Point, Region, Segment};
use std::f64::consts::TAU;

pub(super) type Probe = (f64, f64);
const TOLERANCE: f64 = 0.125; // nm, in local artwork space
const MAX_POINTS: usize = 262_144;

pub(super) fn probe(p: Point) -> Probe {
    (p.0 as f64, p.1 as f64)
}

pub(super) fn inverse((a, b, c, d, x, y): Matrix, p: Probe) -> Result<Probe> {
    let det = a * d - b * c;
    let (u, v) = (p.0 - x as f64, p.1 - y as f64);
    let q = ((d * u - c * v) / det, (a * v - b * u) / det);
    if !q.0.is_finite() || !q.1.is_finite() || !det.is_finite() {
        return Err("invalid transform for sampling a printed side".into());
    }
    Ok(q)
}

fn midpoint(a: Probe, b: Probe) -> Probe {
    ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5)
}
fn distance(a: Probe, b: Probe) -> f64 {
    libm::hypot(a.0 - b.0, a.1 - b.1)
}

fn projection(a: Probe, b: Probe, p: Probe) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    ((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)
}
fn lerp(a: Probe, b: Probe, t: f64) -> Probe {
    (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
}
fn near_chord(a: Probe, b: Probe, p: Probe) -> bool {
    if a == b {
        return distance(p, a) <= TOLERANCE;
    }
    distance(p, lerp(a, b, projection(a, b, p).clamp(0., 1.))) <= TOLERANCE
}

// de Casteljau subdivision keeps the control polygon within the chord tube.
fn cubic(points: &mut Vec<Probe>, [a, b, c, d]: [Probe; 4], depth: usize) -> Result<()> {
    if points.len() >= MAX_POINTS || depth > 48 {
        return Err("cubic curve exceeds the sampling limit".into());
    }
    if near_chord(a, d, b) && near_chord(a, d, c) {
        points.push(d);
        return Ok(());
    }
    let ab = midpoint(a, b);
    let bc = midpoint(b, c);
    let cd = midpoint(c, d);
    let abc = midpoint(ab, bc);
    let bcd = midpoint(bc, cd);
    let middle = midpoint(abc, bcd);
    cubic(points, [a, ab, abc, middle], depth + 1)?;
    cubic(points, [middle, bcd, cd, d], depth + 1)
}

fn points(path: &Path) -> Result<Vec<Probe>> {
    let mut points = vec![probe(path.start)];
    for segment in &path.segments {
        if points.len() >= MAX_POINTS {
            return Err("path exceeds the sampling limit".into());
        }
        let a = *points.last().unwrap();
        let b = probe(segment.end());
        match *segment {
            Segment::Line(_) => points.push(b),
            Segment::Cubic(p, q, _) => cubic(&mut points, [a, probe(p), probe(q), b], 0)?,
            Segment::Arc { center, ccw, .. } => {
                let (x, y) = probe(center);
                let r = distance(a, (x, y));
                let angle = |(px, py): Probe| libm::atan2(py - y, px - x);
                let start = angle(a);
                let end = angle(b);
                let turn = if ccw { 1. } else { -1. };
                let mut sweep = turn * (end - start);
                if sweep <= 0. {
                    sweep += TAU;
                }
                let steps =
                    libm::ceil(sweep / (2. * libm::acos(1. - TOLERANCE / r))).max(1.) as usize;
                if !r.is_finite() || r <= 0. || steps > MAX_POINTS - points.len() {
                    return Err("arc exceeds the sampling limit".into());
                }
                for n in 1..steps {
                    let (s, c) = libm::sincos(start + turn * sweep * (n as f64 / steps as f64));
                    points.push((x + r * c, y + r * s));
                }
                points.push(b);
            }
        }
    }
    if path.closed && points.first() != points.last() {
        points.push(points[0]);
    }
    Ok(points)
}

fn full_circle(path: &Path, p: Probe) -> Option<f64> {
    if let [Segment::Arc { center, to, .. }] = path.segments.as_slice()
        && *to == path.start
    {
        let c = probe(*center);
        return Some(distance(p, c) - distance(probe(path.start), c));
    }
    None
}

pub(super) fn inside(region: &Region, p: Probe) -> Result<bool> {
    let mut odd = false;
    for ring in region {
        if !ring.closed {
            return Err("open contour in fill or clip region".into());
        }
        if let Some(offset) = full_circle(ring, p) {
            odd ^= offset <= 0.;
            continue;
        }
        for edge in points(ring)?.windows(2) {
            let (a, b) = (edge[0], edge[1]);
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1) {
                odd = !odd;
            }
        }
    }
    Ok(odd)
}

pub(super) fn on_stroke(path: &Path, width: i64, p: Probe) -> Result<bool> {
    let radius = width as f64 * 0.5;
    if let Some(offset) = full_circle(path, p) {
        return Ok(offset.abs() <= radius);
    }
    let vertices = points(path)?;
    for (i, edge) in vertices.windows(2).enumerate() {
        let (a, b) = (edge[0], edge[1]);
        // Round joins add a disk at internal vertices. Endpoints are butt-capped.
        if (path.closed || i > 0) && distance(p, a) <= radius {
            return Ok(true);
        }
        let t = projection(a, b, p);
        if (0.0..=1.).contains(&t) && distance(p, lerp(a, b, t)) <= radius {
            return Ok(true);
        }
    }
    Ok(false)
}
