//! Use a chord only when it has a certified deformation to its source segment.
//! Interior points of a monotone arc or a non-flat cubic stay strictly inside
//! its coordinate bounds. Reject overlapping envelopes instead of guessing
//! from a tessellation. The resulting cuts and marks retain analytic curves.
use super::{
    Contact, Edge, MAX_EDGES, Part, Path, Point, Segment, Topology, contact, contains, mid, side,
};
use num_bigint::BigInt;
use num_traits::ToPrimitive;
use std::{collections::BTreeMap, sync::Arc};

type Curve = (Point, Segment);

fn reversed((from, segment): &Curve) -> Curve {
    (
        segment.end(),
        match *segment {
            Segment::Arc { center, ccw, .. } => Segment::Arc {
                center,
                to: *from,
                ccw: !ccw,
            },
            Segment::Cubic(a, b, _) => Segment::Cubic(b, a, *from),
            Segment::Line(_) => unreachable!(),
        },
    )
}

fn hull(points: &[Point]) -> Edge {
    let mut lo = points[0];
    let mut hi = lo;
    for &(x, y) in points {
        lo = (lo.0.min(x), lo.1.min(y));
        hi = (hi.0.max(x), hi.1.max(y));
    }
    (lo, hi)
}

struct Piece {
    chord: Edge,
    bounds: Edge,
}

impl Piece {
    fn conflicts(&self, line: Edge) -> bool {
        match contact(self.chord, line) {
            Contact::Overlap | Contact::Cross => return true,
            Contact::Point
                if [line.0, line.1]
                    .into_iter()
                    .any(|p| p != self.chord.0 && p != self.chord.1 && contains(self.chord, p)) =>
            {
                return true;
            }
            _ => {}
        }
        let ((x, y), (u, v)) = self.bounds;
        let (a, b) = line;
        if x == u
            || y == v
            || a.0.max(b.0) <= x
            || a.0.min(b.0) >= u
            || a.1.max(b.1) <= y
            || a.1.min(b.1) >= v
        {
            return false;
        }
        // Separating axes are the two coordinate axes and the line normal.
        let signs = [(x, y), (u, y), (u, v), (x, v)].map(|p| side(line, mid((p, p))));
        signs.contains(&1) && signs.contains(&-1)
    }

    fn intersects(&self, other: &Self) -> bool {
        let ((x, y), (u, v)) = self.bounds;
        let ((a, b), (c, d)) = other.bounds;
        (x.max(a) < u.min(c) && y.max(b) < v.min(d))
            || self.conflicts(other.chord)
            || other.conflicts(self.chord)
    }
}

fn arc(start: Point, center: Point, to: Point, ccw: bool) -> Result<Vec<Piece>, String> {
    let radius_squared = |p: Point| {
        let x = BigInt::from(p.0) - center.0;
        let y = BigInt::from(p.1) - center.1;
        &x * &x + &y * &y
    };
    let squared = radius_squared(start);
    if start == center || squared != radius_squared(to) {
        return Err("arc radii differ or are zero".into());
    }
    // Even positions are the cardinal directions. Odd ones are open quadrants.
    let dir = if ccw { 1i8 } else { -1 };
    let octant = |p: Point| match (p.0.cmp(&center.0) as i8, p.1.cmp(&center.1) as i8 * dir) {
        (1, 0) => 0,
        (1, 1) => 1,
        (0, 1) => 2,
        (-1, 1) => 3,
        (-1, 0) => 4,
        (-1, -1) => 5,
        (0, -1) => 6,
        _ => 7,
    };
    let begin = octant(start);
    let mut end = octant(to);
    if end < begin || (end == begin && side((center, start), mid((to, to))) * dir <= 0) {
        end += 8;
    }
    let mut points = vec![start];
    for i in (begin + 1..end).filter(|i| i % 2 == 0) {
        let r = squared.sqrt();
        if &r * &r != squared {
            return Err("arc extremum has no exact representation. Split the arc first".into());
        }
        let r = r.to_i128().ok_or("arc radius out of range")?;
        let (dx, dy) = match i % 8 {
            0 => (r, 0),
            2 => (0, r),
            4 => (-r, 0),
            _ => (0, -r),
        };
        let x = i128::from(center.0) + dx;
        let y = i128::from(center.1) + dy * i128::from(dir);
        points.push((
            x.try_into().map_err(|_| "arc extremum out of range")?,
            y.try_into().map_err(|_| "arc extremum out of range")?,
        ));
    }
    points.push(to);
    Ok(points
        .windows(2)
        .map(|p| Piece {
            chord: (p[0], p[1]),
            bounds: hull(p),
        })
        .collect())
}

// Integral de Casteljau subdivision keeps every temporary vertex exact.
fn split([a, b, c, d]: [Point; 4]) -> Option<[[Point; 4]; 2]> {
    let half = |a, b| {
        let (x, y) = mid((a, b));
        (x % 2 == 0 && y % 2 == 0).then_some(((x / 2) as i64, (y / 2) as i64))
    };
    let (ab, bc, cd) = (half(a, b)?, half(b, c)?, half(c, d)?);
    let abc = half(ab, bc)?;
    let bcd = half(bc, cd)?;
    let m = half(abc, bcd)?;
    Some([[a, ab, abc, m], [m, bcd, cd, d]])
}

fn cubic(points: [Point; 4], depth: u8, pieces: &mut Vec<Piece>) -> Result<(), String> {
    let monotone = |values: [i64; 4]| {
        values[0] != values[3] && (values.is_sorted() || values.iter().rev().is_sorted())
    };
    let simple = monotone(points.map(|p| p.0)) || monotone(points.map(|p| p.1));
    if (depth == 0 || !simple)
        && depth < 10
        && let Some(children) = split(points)
    {
        for child in children {
            cubic(child, depth + 1, pieces)?;
        }
    } else if simple {
        pieces.push(Piece {
            chord: (points[0], points[3]),
            bounds: hull(&points),
        });
    } else {
        return Err(
            "cannot rule out a cubic self-intersection. Split the curve into monotone segments"
                .into(),
        );
    }
    Ok(())
}

// Outward integer extrema from dyadic Bernstein enclosures. Tight bounds
// are accepted only when they agree with actual points of the curve.
fn extrema(values: [i64; 4]) -> Result<(i64, i64), String> {
    let mut lo = values[0];
    let mut hi = lo;
    let mut pending = vec![(values.map(BigInt::from), 0usize)];
    while let Some(([a, b, c, d], shift)) = pending.pop() {
        lo = lo.min(
            ((&a).min(&d) >> shift)
                .to_i64()
                .ok_or("curve bounds out of range")?,
        );
        hi = hi.max(
            (-((-(&a).max(&d)) >> shift))
                .to_i64()
                .ok_or("curve bounds out of range")?,
        );
        let (lower, upper) = (BigInt::from(lo) << shift, BigInt::from(hi) << shift);
        if lower <= b && b <= upper && lower <= c && c <= upper {
            continue;
        }
        if shift >= 192 {
            return Err("cannot reliably round the cubic extremum".into());
        }
        let m: BigInt = &a + &d + (&b + &c) * 3;
        pending.push((
            [
                (a.clone() << 3),
                (&a + &b) << 2,
                (&a + (&b << 1) + &c) << 1,
                m.clone(),
            ],
            shift + 3,
        ));
        pending.push((
            [m, (&b + (&c << 1) + &d) << 1, (&c + &d) << 2, d << 3],
            shift + 3,
        ));
    }
    Ok((lo, hi))
}

pub(crate) fn segment_bounds(start: Point, segment: &Segment) -> Result<Edge, String> {
    match *segment {
        Segment::Line(end) => Ok(hull(&[start, end])),
        Segment::Cubic(a, b, end) => {
            let (x0, x1) = extrema([start.0, a.0, b.0, end.0])?;
            let (y0, y1) = extrema([start.1, a.1, b.1, end.1])?;
            Ok(((x0, y0), (x1, y1)))
        }
        Segment::Arc { center, to, ccw } => {
            let pieces = arc(start, center, to, ccw)?;
            let points: Vec<_> = pieces.iter().flat_map(|p| [p.chord.0, p.chord.1]).collect();
            Ok(hull(&points))
        }
    }
}

fn key((a, b): Edge) -> Edge {
    (a.min(b), a.max(b))
}

#[derive(Default)]
struct Curves {
    sources: Vec<Curve>,
    pieces: Vec<Piece>,
    witnesses: BTreeMap<Edge, (usize, Edge, bool)>,
    lines: Vec<Edge>,
    limit_used: usize,
}

impl Curves {
    fn add(&mut self, curve: Curve, segments: &mut Vec<Segment>) -> Result<(), String> {
        let mut parts = vec![];
        let (p, ref seg) = curve;
        match *seg {
            Segment::Line(to) => {
                self.lines.push((p, to));
                segments.push(Segment::Line(to));
                return Ok(());
            }
            Segment::Arc { center, to, ccw } => parts = arc(p, center, to, ccw)?,
            Segment::Cubic(a, b, to) => cubic([p, a, b, to], 0, &mut parts)?,
        }
        segments.extend(parts.iter().map(|s| Segment::Line(s.chord.1)));
        let rev = reversed(&curve);
        if self
            .sources
            .iter()
            .any(|other| *other == curve || *other == rev)
        {
            return Ok(());
        }
        for (idx, piece) in parts.into_iter().enumerate() {
            let edge = piece.chord;
            if self.pieces.iter().any(|other| piece.intersects(other)) {
                return Err(
                    "overlapping curve bounds obscure the shared edge. Split the curves first"
                        .into(),
                );
            }
            self.witnesses
                .insert(key(edge), (self.sources.len(), edge, idx == 0));
            self.pieces.push(piece);
        }
        self.sources.push(curve);
        Ok(())
    }

    fn path(&mut self, path: &Path) -> Result<Arc<Path>, String> {
        let mut segments = vec![];
        let mut p = path.start;
        for s in &path.segments {
            self.add((p, s.clone()), &mut segments)?;
            p = s.end();
            if self.limit_used + segments.len() > MAX_EDGES {
                return Err("curve topology budget exceeded".into());
            }
        }
        self.limit_used += segments.len();
        if path.closed && p != path.start {
            self.limit_used += 1;
            self.lines.push((p, path.start));
        }
        Ok(Arc::new(Path {
            start: path.start,
            closed: path.closed,
            segments,
        }))
    }

    fn restore(&self, edge: Edge, emit: impl FnOnce(Curve)) -> bool {
        let Some(&(id, forward, first)) = self.witnesses.get(&key(edge)) else {
            return true;
        };
        if first {
            let source = &self.sources[id];
            emit(if edge == forward {
                source.clone()
            } else {
                reversed(source)
            });
        }
        false
    }
}

pub(super) fn resolve(sheet: &Part) -> Result<Topology, String> {
    let mut curves = Curves::default();
    let mut straight = Part {
        joints: sheet.joints.clone(),
        material: sheet.material.clone(),
        tracks: sheet.tracks.clone(),
        ..Part::default()
    };
    for face in &sheet.faces {
        let rings = face
            .iter()
            .map(|r| curves.path(r))
            .collect::<Result<Vec<_>, _>>()?;
        straight.faces.push(rings);
    }
    for (name, path) in &mut straight.tracks {
        if name == "slit" {
            *path = curves.path(path)?;
        }
    }
    if curves
        .pieces
        .iter()
        .any(|p| curves.lines.iter().any(|&e| p.conflicts(e)))
    {
        return Err(
            "a line intersects the curve bounds. Split the curve to resolve the topology".into(),
        );
    }
    let mut result = super::resolve_lines(&straight)?;
    result
        .cuts
        .retain(|&edge| curves.restore(edge, |curve| result.curve_cuts.push(curve)));
    result.boundaries.retain(|b| {
        curves.restore(b.edge, |(start, segment)| {
            result.curve_boundaries.push(super::CurveBoundary {
                start,
                segment,
                left: b.left,
                right: b.right,
            });
        })
    });
    result
        .marks
        .retain(|&(_, a, b)| !curves.witnesses.contains_key(&key((a, b))));
    for (i, axis) in result.axes.iter_mut().enumerate() {
        axis.retain(|&edge| curves.restore(edge, |curve| result.curve_axes[i].push(curve)));
        if !result.curve_axes[i].is_empty() {
            let joint = &sheet.joints[i];
            if sheet.needs_axis(i) {
                return Err("a curved shared edge requires a zero fold angle".into());
            }
            if !joint.mark.is_empty() {
                result.curve_marks.extend(
                    result.curve_axes[i]
                        .iter()
                        .map(|(p, s)| (joint.mark.clone(), *p, s.clone())),
                );
            }
        }
    }
    for (p, segment) in curves.sources {
        if matches!(segment, Segment::Cubic(..)) {
            let ((x0, y0), (x1, y1)) = segment_bounds(p, &segment)?;
            let (lo, hi) = &mut result.bounds;
            lo.0 = lo.0.min(x0);
            lo.1 = lo.1.min(y0);
            hi.0 = hi.0.max(x1);
            hi.1 = hi.1.max(y1);
        }
    }
    Ok(result)
}
