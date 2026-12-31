//! Subdivide material coordinates before bending. The same indices drive
//! both skins, the free walls, fit checks and texture lookup.
use crate::{
    form::radians,
    ir::{Axis, Part, Point},
    mesh::{self, Mesh},
    pose::Pose,
    topology::{Edge, Topology, collinear},
};
use std::collections::{HashMap, HashSet};

#[derive(Debug)]
pub struct Surface {
    pub points: Vec<Point>,
    pub triangles: Vec<[u32; 3]>,
    pub walls: Vec<[u32; 2]>,
    pub centers: Vec<Axis>,
    pub normals: Vec<Axis>,
}

struct Band {
    edge: Edge,
    inward: [f64; 2],
    half: f64, // nm
    angle: f64,
}

impl Band {
    /// Signed perpendicular distance in nm; material is to the left.
    fn distance(&self, p: Point) -> f64 {
        let a = self.edge.0;
        (p.0 - a.0) as f64 * self.inward[0] + (p.1 - a.1) as f64 * self.inward[1]
    }
    fn steps(&self, t: i64) -> usize {
        // Bound both the angular step and sagitta on the outer skin (4 µm).
        let a = self.angle.abs() / 2.;
        let squared = (self.half * a + t as f64 * 0.5 * a * a) / 32000.;
        (libm::sqrt(squared).max(a / 5f64.to_radians()).ceil() as usize).max(1)
    }
}

fn bands(item: &Part, top: &Topology, face: usize) -> Result<Vec<Band>, String> {
    let mut result: Vec<Band> = Vec::new();
    // Subdivide in declaration order so mesh indices follow the source.
    let mut ids: Vec<_> = top.neighbours[face].values().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let width = item.material.widths[id];
        if width == 0 {
            continue;
        }
        let &(mut a, mut b) = top.axes[id].first().ok_or("bend has no straight axis")?;
        if item.joints[id].b == face {
            std::mem::swap(&mut a, &mut b);
        }
        let (x, y) = ((b.0 - a.0) as f64, (b.1 - a.1) as f64);
        let len = libm::hypot(x, y);
        let band = Band {
            edge: (a, b),
            inward: [-y / len, x / len],
            half: width as f64 * 0.5,
            angle: radians(item.angle(id)),
        };
        // Several neighbours can use disjoint intervals of one straight crease.
        if let Some(prev) = result
            .iter()
            .find(|p| collinear(p.edge, a) && collinear(p.edge, b))
        {
            if prev.angle != band.angle || prev.half != band.half {
                return Err("bends on the same axis have different widths or poses".into());
            }
        } else {
            result.push(band);
        }
    }
    Ok(result)
}

const BUDGET: &str = "bend subdivision exceeds the mesh budget";

// Clip each original triangle into convex cells. Edges of slit banks can
// share positions but never IDs. Only split each indexed edge once per cut.
fn split(m: &mut Mesh, cells: &mut Vec<Vec<u32>>, band: &Band, cut: f64) -> Result<(), String> {
    let dist: Vec<_> = m
        .points
        .iter()
        .map(|&p| {
            let d = band.distance(p) - cut;
            if d.abs() <= 0.71 { 0. } else { d }
        })
        .collect();
    let offset = |i: u32| dist[i as usize];
    let mut ids = HashMap::new();
    let mut intersection = |a: u32, b: u32| {
        *ids.entry((a.min(b), a.max(b))).or_insert_with(|| {
            let p = m.points[a as usize];
            let q = m.points[b as usize];
            let f = offset(a) / (offset(a) - offset(b));
            let lerp = |x: i64, y: i64| (x as f64 + f * (y - x) as f64).round_ties_even() as i64;
            let i = m.points.len() as u32;
            m.points.push((lerp(p.0, q.0), lerp(p.1, q.1)));
            i
        })
    };
    for i in 0..cells.len() {
        let poly = &cells[i];
        if !poly.iter().any(|&v| offset(v) > 0.) || !poly.iter().any(|&v| offset(v) < 0.) {
            continue;
        }
        let (mut left, mut right) = (Vec::new(), Vec::new());
        let mut a = *poly.last().unwrap();
        for &b in poly {
            if offset(a) * offset(b) < 0. {
                let v = intersection(a, b);
                left.push(v);
                right.push(v);
            }
            if offset(b) <= 0. {
                left.push(b);
            }
            if offset(b) >= 0. {
                right.push(b);
            }
            a = b;
        }
        cells[i] = left;
        cells.push(right);
    }
    for i in 0..m.walls.len() {
        let [a, b] = m.walls[i];
        if offset(a) * offset(b) < 0. {
            let q = intersection(a, b);
            m.walls[i] = [a, q];
            m.walls.push([q, b]);
        }
    }
    if m.points.len() > 262144 || cells.len() > 524288 {
        return Err(BUDGET.into());
    }
    Ok(())
}

fn subdivide(m: &mut Mesh, bands: &[Band], t: i64) -> Result<(), String> {
    let mut cells: Vec<_> = m.triangles.drain(..).map(|tri| tri.to_vec()).collect();
    let mut budget = 16_000_000usize;
    for band in bands {
        let steps = band.steps(t);
        if band.half < 2. * steps as f64 {
            return Err("bend is too narrow to subdivide on the nanometer grid".into());
        }
        if steps > 4096 {
            return Err(BUDGET.into());
        }
        if m.points.iter().any(|&p| band.distance(p) < -0.71) {
            return Err(
                "bend axis crosses other material on this face. Split the face first".into(),
            );
        }
        if !m
            .points
            .iter()
            .any(|&p| band.distance(p) >= band.half - 0.71)
        {
            return Err("bend width exceeds the available material on this face".into());
        }
        for i in 1..=steps {
            budget = budget
                .checked_sub(m.points.len() + cells.len() + m.walls.len())
                .ok_or(BUDGET)?;
            split(m, &mut cells, band, band.half * i as f64 / steps as f64)?;
        }
    }
    for cell in cells {
        for w in cell[1..].windows(2) {
            m.triangles.push([cell[0], w[0], w[1]]);
        }
    }
    Ok(())
}

pub fn build(item: &Part, top: &Topology, poses: &[Pose], face: usize) -> Result<Surface, String> {
    let mut m = mesh::triangulate_with(item, top, face)?;
    let pose = poses.get(face).ok_or("face has no pose")?;
    let bands = bands(item, top, face)?;
    if !bands.is_empty() {
        subdivide(&mut m, &bands, item.material.thickness)?;
    }
    let mut centers = Vec::with_capacity(m.points.len());
    let mut normals = Vec::with_capacity(m.points.len());
    let n = pose.normal();
    for &p in &m.points {
        let mut mapped = None;
        for band in &bands {
            let d = band.distance(p);
            if d >= band.half - 0.71 {
                continue;
            }
            if mapped.is_some() {
                return Err("bend regions overlap. Add corner relief or split the face".into());
            }
            let s = band.half - d.max(0.);
            mapped = Some(pose.sample(p, band.edge, s / 1e6, band.angle * s / (2. * band.half)));
        }
        let (q, normal) = mapped.unwrap_or_else(|| (pose.at(p), n));
        centers.push(q);
        normals.push(normal);
    }
    Ok(Surface {
        points: m.points,
        triangles: m.triangles,
        walls: m.walls,
        centers,
        normals,
    })
}

// A bend can also run into an unbent auxiliary join. Compare both skins
// before export: cancelling interior edges leaves just the paired seams.
pub(crate) fn check_seams(item: &Part, faces: &[Surface]) -> Result<(), String> {
    if !item.material.widths.iter().any(|&w| w > 0) {
        return Ok(());
    }
    let half = item.material.thickness as f64 / 2e6;
    let mut pending: HashMap<Edge, (usize, usize, usize)> = HashMap::new();
    for (id, s) in faces.iter().enumerate() {
        let mut boundary = HashSet::new();
        for &[a, b, c] in &s.triangles {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                if !boundary.remove(&(j, i)) {
                    boundary.insert((i, j));
                }
            }
        }
        for &[i, j] in &s.walls {
            boundary.remove(&(i, j));
        }
        for (i, j) in boundary {
            let (i, j) = (i as usize, j as usize);
            let (a, b) = (s.points[i], s.points[j]);
            if let Some((other, l, r)) = pending.remove(&(b, a)) {
                let f = &faces[other];
                for (v, u) in [(i, r), (j, l)] {
                    for k in 0..3 {
                        let delta = (s.centers[v][k] - f.centers[u][k]).abs();
                        let skin = half * (s.normals[v][k] - f.normals[u][k]).abs();
                        if delta + skin > 1e-6 {
                            return Err(format!(
                                "bend mapping is discontinuous at the joint between faces {id} and {other}"
                            ));
                        }
                    }
                }
            } else {
                pending.insert((a, b), (id, i, j));
            }
        }
    }
    if !pending.is_empty() {
        return Err(
            "bend subdivisions differ across the joint. Split the face or add relief".into(),
        );
    }
    Ok(())
}
