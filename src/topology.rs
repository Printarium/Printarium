//! Exact topology in material coordinates. No snapping or pose tolerance.
use crate::ir::{Part, Path, Point, Segment};
use num_bigint::{BigInt, Sign};
use std::collections::{BTreeMap, HashSet, VecDeque};

mod curves;
mod slits;

pub(crate) use curves::segment_bounds;

pub type Edge = (Point, Point);
#[derive(Debug)]
pub struct Boundary {
    /// Directed so the first incident face lies to the left.
    pub edge: Edge,
    pub left: usize,
    pub right: Option<usize>,
}

#[derive(Debug)]
pub struct CurveBoundary {
    pub start: Point,
    pub segment: Segment,
    pub left: usize,
    pub right: Option<usize>,
}

#[derive(Debug)]
pub struct Topology {
    pub cuts: Vec<Edge>,
    pub marks: Vec<(String, Point, Point)>,
    pub curve_cuts: Vec<(Point, Segment)>,
    pub curve_marks: Vec<(String, Point, Segment)>,
    pub curve_axes: Vec<Vec<(Point, Segment)>>,
    /// One list per joint, each edge following the boundary of joint.a.
    pub axes: Vec<Vec<Edge>>,
    pub bounds: (Point, Point),
    pub boundaries: Vec<Boundary>,
    pub curve_boundaries: Vec<CurveBoundary>,
    /// Neighbour face -> joint, in face order. Shared by unfolding and assembly.
    pub(crate) neighbours: Vec<BTreeMap<usize, usize>>,
    pub(crate) parent: Vec<usize>,
    pub(crate) tree: Vec<(usize, usize, usize)>,
    pub(crate) cycles: Vec<(usize, usize, usize)>,
}

impl Topology {
    /// Public geometry entry points accept a separately supplied Part.
    pub(crate) fn check_shape(&self, sheet: &Part) -> Result<(), String> {
        let n = self.tree.len() + self.cycles.len();
        if sheet.faces.len() != self.neighbours.len()
            || sheet.joints.len() != n
            || sheet.material.widths.len() != n
            || self.axes.len() != n
            || self.curve_axes.len() != n
        {
            return Err("sheet does not match the fold axis topology".into());
        }
        Ok(())
    }
}

type Ring = Vec<Edge>;
type Face = Vec<Ring>;
type Probe = (i128, i128); // twice the coordinate; even a half-nanometre midpoint is exact.
const MAX_EDGES: usize = 8192;

fn mid((a, b): Edge) -> Probe {
    (
        i128::from(a.0) + i128::from(b.0),
        i128::from(a.1) + i128::from(b.1),
    )
}

fn side((a, b): Edge, p: Probe) -> i8 {
    let (x, y) = (i128::from(a.0), i128::from(a.1));
    let (dx, dy) = (i128::from(b.0) - x, i128::from(b.1) - y);
    let (u, v) = (p.0 - 2 * x, p.1 - 2 * y);
    if let (Some(l), Some(r)) = (dx.checked_mul(v), dy.checked_mul(u)) {
        return l.cmp(&r) as i8;
    }
    (BigInt::from(dx) * v).cmp(&(BigInt::from(dy) * u)) as i8
}

fn between((a, b): Edge, p: Point) -> bool {
    a.min(b) <= p && p <= a.max(b)
}
fn contains(e: Edge, p: Point) -> bool {
    between(e, p) && collinear(e, p)
}
pub(crate) fn collinear(e: Edge, p: Point) -> bool {
    side(e, mid((p, p))) == 0
}

#[derive(PartialEq, Eq)]
enum Contact {
    None,
    Point,
    Cross,
    Overlap,
}

fn contact(e: Edge, f: Edge) -> Contact {
    let ((a, b), (c, d)) = (e, f);
    if a.0.max(b.0) < c.0.min(d.0)
        || c.0.max(d.0) < a.0.min(b.0)
        || a.1.max(b.1) < c.1.min(d.1)
        || c.1.max(d.1) < a.1.min(b.1)
    {
        return Contact::None;
    }
    let x = side(e, mid((c, c)));
    let y = side(e, mid((d, d)));
    if x == 0 && y == 0 {
        return if a.min(b).max(c.min(d)) < a.max(b).min(c.max(d)) {
            Contact::Overlap
        } else {
            Contact::Point
        };
    }
    let z = side(f, mid((a, a)));
    let w = side(f, mid((b, b)));
    if x * y > 0 || z * w > 0 {
        Contact::None
    } else if x * y < 0 && z * w < 0 {
        Contact::Cross
    } else {
        Contact::Point
    }
}

/// Even/odd ray crossing. Call only after boundary intersections have been excluded.
fn inside(ring: &Ring, p: Probe) -> bool {
    let mut odd = false;
    for &(a, b) in ring {
        if (2 * i128::from(a.1) > p.1) != (2 * i128::from(b.1) > p.1)
            && (side((a, b), p) > 0) == (b.1 > a.1)
        {
            odd = !odd;
        }
    }
    odd
}

fn material(face: &Face, p: Probe) -> bool {
    inside(&face[0], p) && !face[1..].iter().any(|h| inside(h, p))
}

fn lines(path: &Path) -> Result<Vec<Edge>, String> {
    if path.segments.is_empty() || path.segments.len() > MAX_EDGES {
        return Err("path is empty or exceeds the straight-edge topology budget".into());
    }
    let mut edges = Vec::new();
    let mut prev = path.start;
    for s in &path.segments {
        let Segment::Line(p) = *s else {
            return Err("this topology requires straight boundaries and slits".into());
        };
        if prev == p {
            return Err("zero-length edge".into());
        }
        edges.push((prev, p));
        prev = p;
    }
    if path.closed && prev != path.start {
        edges.push((prev, path.start));
    }
    Ok(edges)
}

fn ring(path: &Path, hole: bool) -> Result<Ring, String> {
    if !path.closed {
        return Err("material boundaries must be explicitly closed".into());
    }
    let mut edges = lines(path)?;
    let mut area = BigInt::from(0);
    let mut vertices = HashSet::new();
    for &(a, b) in &edges {
        if !vertices.insert(a) {
            return Err("contour visits the same vertex twice".into());
        }
        area += i128::from(a.0) * i128::from(b.1) - i128::from(a.1) * i128::from(b.0);
    }
    if area.sign() == Sign::NoSign {
        return Err("contour has zero area".into());
    }
    if (area.sign() == Sign::Minus) != hole {
        edges.reverse();
        for (a, b) in &mut edges {
            std::mem::swap(a, b);
        }
    }
    Ok(edges)
}

// Split at every incident endpoint, including T junctions. A sorted edge key
// records each physical interval once, independent of the author's winding.
fn boundaries(faces: &[Face]) -> Result<Vec<Boundary>, String> {
    let mut edges = Vec::new();
    for (f, rings) in faces.iter().enumerate() {
        for (r, ring) in rings.iter().enumerate() {
            edges.extend(ring.iter().map(|&e| (f, r, e)));
        }
    }
    let mut atoms = BTreeMap::<Edge, Boundary>::new();
    for &(f, r, e) in &edges {
        let mut points = vec![e.0, e.1];
        for &(g, s, b) in &edges {
            if f == g && r == s && e == b {
                continue;
            }
            let hit = contact(e, b);
            if hit == Contact::None {
                continue;
            }
            if f == g {
                if r == s && hit == Contact::Point && (e.0 == b.1 || e.1 == b.0) {
                    continue;
                }
                return Err(format!(
                    "face {f} has a self-intersection, overlapping contours or a hole touching the boundary"
                ));
            }
            if hit == Contact::Cross || (hit == Contact::Overlap && (e.0 < e.1) == (b.0 < b.1)) {
                return Err(format!("faces {f} and {g} overlap"));
            }
            for p in [b.0, b.1] {
                if e.0 != p && e.1 != p && contains(e, p) {
                    points.push(p);
                }
            }
        }
        points.sort_unstable();
        points.dedup();
        for pair in points.windows(2) {
            let key = (pair[0], pair[1]);
            let oriented = if e.0 < e.1 { key } else { (key.1, key.0) };
            if let Some(old) = atoms.get_mut(&key) {
                if old.right.is_some() || old.edge == oriented || old.left == f {
                    return Err("boundary is reused or has conflicting orientations".into());
                }
                old.right = Some(f);
            } else {
                atoms.insert(
                    key,
                    Boundary {
                        edge: oriented,
                        left: f,
                        right: None,
                    },
                );
            }
        }
    }
    for (id, face) in faces.iter().enumerate() {
        for (h, ring) in face.iter().enumerate().skip(1) {
            let p = mid(ring[0]);
            if !inside(&face[0], p)
                || face
                    .iter()
                    .enumerate()
                    .skip(1)
                    .any(|(i, r)| i != h && inside(r, p))
            {
                return Err(format!(
                    "face {id} has a hole outside the outer boundary or inside another hole"
                ));
            }
        }
    }
    // An atomic edge can no longer cross any boundary. A strict interior
    // midpoint therefore detects containment as well as concave overlap.
    for part in atoms.values() {
        for (other, face) in faces.iter().enumerate() {
            if other != part.left && Some(other) != part.right && material(face, mid(part.edge)) {
                return Err(format!("faces {} and {other} overlap", part.left));
            }
        }
    }
    Ok(atoms.into_values().collect())
}

pub fn resolve(sheet: &Part) -> Result<Topology, String> {
    let m = &sheet.material;
    if m.widths.len() != sheet.joints.len() || m.widths.iter().any(|&w| w < 0) || m.thickness < 0 {
        return Err(
            "each joint needs a bend width. Widths and material thickness must be nonnegative"
                .into(),
        );
    }
    if sheet
        .faces
        .iter()
        .flatten()
        .chain(
            sheet
                .tracks
                .iter()
                .filter(|(name, _)| name == "slit")
                .map(|(_, path)| path),
        )
        .any(|p| p.segments.iter().any(|s| !matches!(s, Segment::Line(_))))
    {
        curves::resolve(sheet)
    } else {
        resolve_lines(sheet)
    }
}

fn resolve_lines(sheet: &Part) -> Result<Topology, String> {
    let n = sheet.faces.len();
    if n == 0 || n > MAX_EDGES {
        return Err("sheet has no faces or exceeds the straight-edge topology budget".into());
    }
    let mut faces = Vec::new();
    let mut count = 0;
    let mut min = (i64::MAX, i64::MAX);
    let mut max = (i64::MIN, i64::MIN);
    for (f, region) in sheet.faces.iter().enumerate() {
        if region.is_empty() {
            return Err(format!("face {f} has no outer boundary"));
        }
        let mut face = Vec::new();
        for (r, path) in region.iter().enumerate() {
            let edges = ring(path, r != 0).map_err(|m| format!("face {f} ring {r}: {m}"))?;
            count += edges.len();
            if count > MAX_EDGES {
                return Err("straight-edge topology budget exceeded".into());
            }
            for &((x, y), _) in &edges {
                min = (min.0.min(x), min.1.min(y));
                max = (max.0.max(x), max.1.max(y));
            }
            face.push(edges);
        }
        faces.push(face);
    }

    let mut neighbours = vec![BTreeMap::new(); n];
    for (i, j) in sheet.joints.iter().enumerate() {
        if j.a >= n || j.b >= n || j.a == j.b {
            return Err(format!("joint {i} has an invalid face index"));
        }
        if neighbours[j.a].insert(j.b, i).is_some() {
            return Err(format!("duplicate joint between faces {} and {}", j.a, j.b));
        }
        if matches!(j.mark.as_str(), "cut" | "slit") {
            return Err(format!("joint {i} uses a reserved cut mark"));
        }
        neighbours[j.b].insert(j.a, i);
    }
    // Discover each face once. Non-tree joints are checked in increasing
    // face order after the tree has assigned all offsets or poses.
    let mut parent = vec![usize::MAX; n];
    parent[0] = 0;
    let mut tree = Vec::with_capacity(n - 1);
    let mut cycles = Vec::new();
    let mut queue = VecDeque::from([0]);
    while let Some(a) = queue.pop_front() {
        for (&b, &id) in &neighbours[a] {
            if parent[b] == usize::MAX {
                tree.push((a, b, id));
                parent[b] = a;
                queue.push_back(b);
            } else if a < b && parent[a] != b {
                cycles.push((a, b, id));
            }
        }
    }
    if tree.len() != n - 1 {
        return Err("joints must connect all faces of a sheet".into());
    }
    cycles.sort_unstable();
    let boundaries = boundaries(&faces)?;
    let mut axes: Vec<Vec<Edge>> = vec![Vec::new(); sheet.joints.len()];
    let mut cuts = Vec::new();
    let mut marks = Vec::new();
    for boundary in &boundaries {
        let (p, q) = boundary.edge;
        if let Some(&i) = boundary
            .right
            .and_then(|b| neighbours[boundary.left].get(&b))
        {
            let joint = &sheet.joints[i];
            let axis = if boundary.left == joint.a {
                (p, q)
            } else {
                (q, p)
            };
            if sheet.needs_axis(i)
                && let Some(&first) = axes[i].first()
                && (!collinear(first, p)
                    || !collinear(first, q)
                    || (first.0 < first.1) != (axis.0 < axis.1))
            {
                return Err(format!(
                    "joint {i} requires collinear edges in the same direction for a nonzero fold angle"
                ));
            }
            axes[i].push(axis);
            if !joint.mark.is_empty() {
                marks.push((joint.mark.clone(), axis.0, axis.1));
            }
        } else {
            cuts.push((p, q));
        }
    }
    if let Some(i) = axes.iter().position(Vec::is_empty) {
        return Err(format!("joint {i} has no shared edge of positive length"));
    }
    let slits = slits::validate(sheet, &faces, &cuts, MAX_EDGES - count)?;
    cuts.extend(slits);
    Ok(Topology {
        neighbours,
        parent,
        tree,
        cycles,
        cuts,
        marks,
        curve_cuts: Vec::new(),
        curve_marks: Vec::new(),
        curve_axes: vec![Vec::new(); sheet.joints.len()],
        axes,
        bounds: (min, max),
        boundaries,
        curve_boundaries: Vec::new(),
    })
}

#[cfg(test)]
mod curve_tests;
#[cfg(test)]
mod tests;
