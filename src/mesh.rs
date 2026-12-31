//! Triangulate one material domain at a time, in unfolded nanometres.
//! The analytic topology determines which edges belong to each face. Only
//! mesh generation approximates them; adjacent faces share the same samples.
use crate::ir::{Part, Point};
use crate::topology::{self, Edge, Topology};
use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

mod flatten;
#[cfg(test)]
mod tests;

type Cdt = ConstrainedDelaunayTriangulation<Point2<f64>>;
const MAX_EDGES: usize = 65_536;

#[derive(Debug)]
pub struct Mesh {
    pub points: Vec<Point>,
    pub triangles: Vec<[u32; 3]>,
    /// Free edges with material on the left, including both banks of a slit.
    pub walls: Vec<[u32; 2]>,
}

pub fn triangulate(sheet: &Part, face: usize) -> Result<Mesh, String> {
    triangulate_with(sheet, &topology::resolve(sheet)?, face)
}

/// Reuse the topology resolved for this sheet when exporting many faces.
pub fn triangulate_with(sheet: &Part, top: &Topology, face: usize) -> Result<Mesh, String> {
    top.check_shape(sheet)?;
    if face >= sheet.faces.len() {
        return Err("mesh face index out of bounds".into());
    }
    let linked = &top.neighbours[face];
    let free = |left, right: Option<usize>| {
        right.is_none_or(|r| !linked.contains_key(if left == face { &r } else { &left }))
    };
    let mut boundary = Vec::new();
    let mut walls = Vec::new();
    for b in &top.boundaries {
        if b.left == face || b.right == Some(face) {
            let (a, z) = b.edge;
            flatten::line(&mut boundary, if b.left == face { (a, z) } else { (z, a) })?;
            walls.resize(boundary.len(), free(b.left, b.right));
        }
    }
    for b in &top.curve_boundaries {
        if b.left == face || b.right == Some(face) {
            let first = boundary.len();
            flatten::segment(&mut boundary, b.start, &b.segment)?;
            walls.resize(boundary.len(), free(b.left, b.right));
            if b.left != face {
                for edge in &mut boundary[first..] {
                    std::mem::swap(&mut edge.0, &mut edge.1);
                }
            }
        }
    }
    let mut cuts = Vec::new();
    let mut budget = 0usize;
    for (name, path) in &sheet.tracks {
        if name != "slit" {
            continue;
        }
        let first = cuts.len();
        let mut start = path.start;
        for s in &path.segments {
            flatten::segment(&mut cuts, start, s)?;
            start = s.end();
        }
        budget += cuts.len() - first;
        if budget + boundary.len() > MAX_EDGES {
            return Err("slits exceed the material mesh budget".into());
        }
        // Topology already established that every open cut stays in one face.
        if !inside(&boundary, *cuts.get(first).ok_or("slit has no segments")?) {
            cuts.truncate(first)
        }
    }
    triangulate_edges(&boundary, &walls, &cuts)
}

// All coordinates are bounded before these exact integer predicates run.
fn cross((x, y): Point, (u, v): Point) -> i128 {
    i128::from(x) * i128::from(v) - i128::from(y) * i128::from(u)
}
fn sub((x, y): Point, (u, v): Point) -> Point {
    (x - u, y - v)
}
fn inside(edges: &[Edge], (p, q): Edge) -> bool {
    let mid = (p.0 + q.0, p.1 + q.1);
    let mut odd = false;
    for &(a, b) in edges {
        if (2 * a.1 > mid.1) != (2 * b.1 > mid.1)
            && (cross(sub(b, a), sub(mid, (2 * a.0, 2 * a.1))) > 0) == (b.1 > a.1)
        {
            odd = !odd;
        }
    }
    odd
}

fn cut_points(cuts: &[Edge], points: &mut BTreeSet<Point>) -> Result<(), String> {
    let mut edges: Vec<_> = cuts.iter().map(|&(a, b)| (a.min(b), a.max(b))).collect();
    edges.sort_unstable();
    let mut checks = 0;
    for (i, &(a, b)) in edges.iter().enumerate() {
        points.extend([a, b]);
        let (x, y) = sub(b, a);
        let (mut m, mut n) = (x.abs(), y.abs());
        while n != 0 {
            (m, n) = (n, m % n)
        }
        let step = (x / m, y / m);
        let sample = |t: i64| (a.0 + step.0 * t, a.1 + step.1 * t);
        // Two interior tips otherwise produce the same indexed edge on both banks.
        if m > 1 {
            points.insert(sample(m / 2));
        }
        for &(c, d) in &edges[i + 1..] {
            if c.0 > b.0 {
                break;
            }
            checks += 1;
            if checks > 16_000_000 {
                return Err("slit intersections exceed the mesh budget".into());
            }
            let v = sub(d, c);
            let opposite = |x: i128, y: i128| x.signum() * y.signum() == -1;
            if opposite(cross(step, sub(c, a)), cross(step, sub(d, a)))
                && opposite(cross(v, sub(a, c)), cross(v, sub(b, c)))
            {
                // Parametrize by the primitive lattice step. All products
                // fit i128; no rounded intersection may enter a constraint.
                let num = cross(sub(c, a), v);
                let den = cross(step, v);
                if num % den != 0 {
                    return Err(
                        "slit intersection falls off the nanometer grid. Split the slit first"
                            .into(),
                    );
                }
                points.insert(sample((num / den) as i64));
            }
        }
    }
    Ok(())
}

fn point(p: Point2<f64>) -> Point {
    (p.x as i64, p.y as i64)
}

fn triangulate_edges(boundary: &[Edge], walls: &[bool], cuts: &[Edge]) -> Result<Mesh, String> {
    let mut points = BTreeSet::new();
    let mut area = 0;
    for &(a, b) in boundary {
        if !points.insert(a) {
            return Err("boundaries touch or overlap after curve flattening".into());
        }
        area += cross(a, b);
    }
    cut_points(cuts, &mut points)?;
    let mut cdt = Cdt::bulk_load(
        points
            .into_iter()
            .map(|(x, y)| Point2::new(x as f64, y as f64))
            .collect(),
    )
    .map_err(|e| format!("material triangulation failed: {e}"))?;
    let ids: BTreeMap<_, _> = cdt
        .vertices()
        .map(|v| (point(v.position()), v.fix()))
        .collect();

    // A boundary has material on its left. A zero-width slit has material
    // on BOTH sides. Insertion can subdivide either edge at existing vertices.
    let mut required = HashMap::new();
    let mut seed = None;
    for (i, &(a, b)) in boundary.iter().chain(cuts).enumerate() {
        let parts = cdt.try_add_constraint(
            *ids.get(&a).ok_or("missing start vertex in mesh")?,
            *ids.get(&b).ok_or("missing end vertex in mesh")?,
        );
        if parts.is_empty() {
            return Err("mesh constraints cross. Split them at the intersection".into());
        }
        for id in parts {
            seed.get_or_insert(id);
            let e = cdt.directed_edge(id);
            let (u, v) = (e.from().index(), e.to().index());
            let free = walls.get(i).copied().unwrap_or(true);
            if required.insert((u, v), free).is_some()
                || (i >= boundary.len() && required.insert((v, u), true).is_some())
            {
                return Err("duplicate mesh constraint".into());
            }
        }
    }
    let seed = cdt
        .directed_edge(seed.ok_or("material mesh has no boundary")?)
        .face();
    let mut queue = vec![seed];
    let mut seen = vec![false; cdt.num_all_faces()];
    let mut fans = vec![u32::MAX; cdt.num_directed_edges()];
    let mut seams = HashSet::new();
    let mut mesh = Mesh {
        points: vec![],
        triangles: vec![],
        walls: vec![],
    };
    while let Some(f) = queue.pop() {
        if std::mem::replace(&mut seen[f.index()], true) {
            continue;
        }
        let face = f
            .as_inner()
            .ok_or("mesh extends beyond the material boundary")?;
        let edges = face.adjacent_edges();
        let [a, b, c] = face.positions().map(point);
        let twice = cross(sub(b, a), sub(c, a));
        if twice <= 0 {
            return Err("mesh triangle is degenerate or has reversed winding".into());
        }
        area -= twice;
        let mut triangle = [0; 3];
        for (i, e) in edges.into_iter().enumerate() {
            if !e.is_constraint_edge() {
                queue.push(e.rev().face());
            }
            if fans[e.index()] == u32::MAX {
                // A vertex is shared only within an uninterrupted fan of
                // material. Each side of a cut receives its own index.
                let index = mesh.points.len() as u32;
                mesh.points.push(point(e.from().position()));
                let mut start = e;
                while !start.is_constraint_edge() {
                    start = start.cw();
                    if start == e {
                        break;
                    }
                }
                let mut ray = start;
                loop {
                    fans[ray.index()] = index;
                    ray = ray.ccw();
                    if ray == start || ray.is_constraint_edge() {
                        break;
                    }
                }
            }
            triangle[i] = fans[e.index()];
        }
        for (i, e) in edges.into_iter().enumerate() {
            if e.is_constraint_edge() {
                let (a, b) = (triangle[i], triangle[(i + 1) % 3]);
                let free = required
                    .remove(&(e.from().index(), e.to().index()))
                    .ok_or("inconsistent material boundary orientation")?;
                if free {
                    mesh.walls.push([a, b]);
                }
                if !seams.insert((a.min(b), a.max(b))) {
                    return Err("cannot separate the slit edges on the nanometer grid".into());
                }
            }
        }
        mesh.triangles.push(triangle);
    }
    if area != 0 || !required.is_empty() {
        return Err("mesh does not fully cover the material or the hole boundaries".into());
    }
    Ok(mesh)
}
