//! Construction and reflection in the developed blank's integer coordinates.
use crate::{
    ir::{Path, Point, Region, Segment, Segment::Line},
    topology::{Edge, segment_bounds},
};
use std::sync::Arc;

type Result<T> = std::result::Result<T, String>;

pub(crate) fn extents<'a>(paths: impl Iterator<Item = &'a Arc<Path>>) -> Result<Edge> {
    let (mut x, mut y, mut u, mut v) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for path in paths {
        let mut p = path.start;
        for s in &path.segments {
            let ((l, b), (r, t)) = segment_bounds(p, s)?;
            (x, y, u, v) = (x.min(l), y.min(b), u.max(r), v.max(t));
            p = s.end();
        }
    }
    if x > u {
        return Err("empty geometry has no bounds".into());
    }
    Ok(((x, y), (u, v)))
}

pub(crate) fn bounds(region: &Region) -> Result<Edge> {
    extents(region.iter())
}

pub(crate) fn rectangle(region: &Region) -> Result<Edge> {
    let err = "expected a single axis-aligned rectangle";
    let [p] = &region[..] else {
        return Err(err.into());
    };
    // A developed face can omit the closing line. Drawn paths include it.
    let [Line(b), Line(c), Line(d), rest @ ..] = &p.segments[..] else {
        return Err(err.into());
    };
    let (x, y) = p.start;
    let (u, v) = *c;
    if !p.closed
        || x == u
        || y == v
        || !(rest.is_empty() || rest == [Line(p.start)])
        || ![(*b, *d), (*d, *b)].contains(&((x, v), (u, y)))
    {
        return Err(err.into());
    }
    Ok(((x.min(u), y.min(v)), (x.max(u), y.max(v))))
}

pub(crate) fn reflect(region: &Region, faces: &[Region]) -> Result<Region> {
    let ((x, _), (u, _)) = extents(faces.iter().flatten())?;
    let twice_axis = i128::from(x) + i128::from(u);
    let flip = |(x, y): Point| -> Result<Point> {
        let reflected = twice_axis - i128::from(x);
        Ok((
            reflected
                .try_into()
                .map_err(|_| "reflected coordinate overflow")?,
            y,
        ))
    };
    let mut output = Vec::with_capacity(region.len());
    for path in region {
        let mut segments = Vec::with_capacity(path.segments.len());
        for s in &path.segments {
            segments.push(match *s {
                Line(to) => Line(flip(to)?),
                Segment::Cubic(a, b, c) => Segment::Cubic(flip(a)?, flip(b)?, flip(c)?),
                Segment::Arc { center, to, ccw } => Segment::Arc {
                    center: flip(center)?,
                    to: flip(to)?,
                    ccw: !ccw,
                },
            });
        }
        output.push(Arc::new(Path {
            start: flip(path.start)?,
            segments,
            closed: path.closed,
        }));
    }
    Ok(output)
}

fn add(x: i64, delta: i64) -> Result<i64> {
    x.checked_add(delta)
        .ok_or_else(|| "shape coordinate overflow".into())
}

fn ring(start: Point, segments: Vec<Segment>) -> Region {
    vec![Arc::new(Path {
        start,
        segments,
        closed: true,
    })]
}

pub(crate) fn rect(start @ (x, y): Point, (w, h): Point) -> Result<Region> {
    if w <= 0 || h <= 0 {
        return Err("rectangle dimensions must be positive".into());
    }
    let (u, v) = (add(x, w)?, add(y, h)?);
    Ok(ring(
        start,
        vec![Line((u, y)), Line((u, v)), Line((x, v)), Line(start)],
    ))
}

fn arc(center: Point, to: Point) -> Segment {
    Segment::Arc {
        center,
        to,
        ccw: true,
    }
}

pub(crate) fn disk(center: Point, r: i64) -> Result<Region> {
    if r <= 0 {
        return Err("disk radius must be positive".into());
    }
    let to = (add(center.0, r)?, center.1);
    let result = ring(to, vec![arc(center, to)]);
    bounds(&result)?;
    Ok(result)
}

pub(crate) fn outset(area: &Region, r: i64) -> Result<Region> {
    if r < 0 {
        return Err("outset amount must be nonnegative".into());
    }
    if r == 0 {
        return Ok(area.clone());
    }
    let (frame, radius, ccw, first) = contour(area)?;
    let expanded = add(radius, r)?;
    if frame.0 == frame.1 {
        disk(frame.0, expanded)
    } else {
        rounded(frame, expanded, ccw, first)
    }
}

// Each supported contour is a rectangle plus a radius. A point plus a radius
// is a disk. Expansion and clearance use the same proof of the original path.
fn contour(area: &Region) -> Result<(Edge, i64, bool, usize)> {
    if let [p] = &area[..]
        && let [Segment::Arc { center, to, .. }] = &p.segments[..]
        && *to == p.start
    {
        let (_, (right, _)) = bounds(area)?;
        let radius = right.checked_sub(center.0).ok_or("disk radius overflow")?;
        return Ok(((*center, *center), radius, true, 0));
    }
    if let Ok(rect) = rectangle(area) {
        return Ok((rect, 0, true, 0));
    }
    // A second offset keeps the four centers fixed. Prove the input is the
    // exact canonical contour, allowing either winding and any starting point.
    let err = "outset requires a rectangle, rounded rectangle or full circular arc";
    let [path] = &area[..] else {
        return Err(err.into());
    };
    if !path.closed || path.segments.len() != 8 {
        return Err(err.into());
    }
    let (radius, ccw) = path
        .segments
        .iter()
        .find_map(|s| match *s {
            Segment::Arc { center, to, ccw } => {
                let d = center.0.abs_diff(to.0).max(center.1.abs_diff(to.1));
                Some((i64::try_from(d).ok()?, ccw))
            }
            _ => None,
        })
        .ok_or(err)?;
    let ((l, b), (u, t)) = bounds(area)?;
    let frame = (
        (add(l, radius)?, add(b, radius)?),
        (add(u, -radius)?, add(t, -radius)?),
    );
    let reference = rounded(frame, radius, ccw, 0)?;
    let segments = &reference[0].segments;
    let index = segments
        .iter()
        .position(|s| s.end() == path.start)
        .ok_or(err)?;
    let first = (index + 1) % segments.len();
    if !segments
        .iter()
        .cycle()
        .skip(first)
        .take(8)
        .eq(&path.segments)
    {
        return Err(err.into());
    }
    Ok((frame, radius, ccw, first))
}

pub(crate) fn clearance(area: &Region) -> Option<impl Fn((f64, f64)) -> f64> {
    let ((lo, hi), radius, _, _) = contour(area).ok()?;
    let ((l, b), (r, t)) = (crate::graphics::mm(lo), crate::graphics::mm(hi));
    Some(move |(x, y): (f64, f64)| {
        let dx = (l - x).max(x - r);
        let dy = (b - y).max(y - t);
        radius as f64 / 1e6 - dx.max(dy).min(0.) - dx.max(0.).hypot(dy.max(0.))
    })
}

fn rounded(((x, y), (u, v)): Edge, r: i64, ccw: bool, first: usize) -> Result<Region> {
    if x >= u || y >= v || r <= 0 {
        return Err("invalid rounded rectangle".into());
    }
    let (left, bottom, right, top) = (add(x, -r)?, add(y, -r)?, add(u, r)?, add(v, r)?);
    let (y, v, bottom, top) = if ccw {
        (y, v, bottom, top)
    } else {
        (v, y, top, bottom)
    };
    let arc = |center, to| Segment::Arc { center, to, ccw };
    let mut segments = vec![
        Line((u, bottom)),
        arc((u, y), (right, y)),
        Line((right, v)),
        arc((u, v), (u, top)),
        Line((x, top)),
        arc((x, v), (left, v)),
        Line((left, y)),
        arc((x, y), (x, bottom)),
    ];
    segments.rotate_left(first);
    Ok(ring(segments[7].end(), segments))
}

#[test]
fn rounded_pass_keeps_corner_centers_and_winding() {
    let frame = ((2_800_000, 2_800_000), (82_800_000, 51_200_000));
    for ccw in [true, false] {
        for start in 0..8 {
            let pass = rounded(frame, 2_800_000, ccw, start).unwrap();
            let extended = outset(&pass, 3_000_000).unwrap();
            assert_eq!(extended, rounded(frame, 5_800_000, ccw, start).unwrap());
            assert_eq!(
                bounds(&extended).unwrap(),
                ((-3_000_000, -3_000_000), (88_600_000, 57_000_000))
            );
        }
    }
    let mut pass = rounded(frame, 2_800_000, true, 0).unwrap();
    Arc::get_mut(&mut pass[0]).unwrap().segments[1] = Line((85_600_000, 2_800_000));
    assert!(outset(&pass, 3_000_000).is_err());
}
