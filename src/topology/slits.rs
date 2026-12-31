//! A zero-width slit must not split its supporting face. Contract each ring to
//! one vertex. A cycle in the resulting planar graph separates a material patch.
use super::{Contact, Edge, Face, Part, contact, contains, lines, material, mid};
use num_bigint::BigInt;
use num_rational::BigRational;
use std::collections::{BTreeMap, BTreeSet};

type Crossing = (BigRational, BigRational);

fn junction(e: Edge, f: Edge) -> Crossing {
    let ((a, b), (c, d)) = (e, f);
    let x = BigInt::from(a.0);
    let y = BigInt::from(a.1);
    let vx = BigInt::from(b.0) - &x;
    let vy = BigInt::from(b.1) - &y;
    let wx = BigInt::from(d.0) - c.0;
    let wy = BigInt::from(d.1) - c.1;
    let num = (BigInt::from(c.0) - &x) * &wy - (BigInt::from(c.1) - &y) * &wx;
    let den = &vx * wy - &vy * wx;
    (
        BigRational::new(x * &den + vx * &num, den.clone()),
        BigRational::new(y * &den + vy * num, den),
    )
}

#[derive(Default)]
struct Forest(Vec<usize>);

impl Forest {
    fn add(&mut self) -> usize {
        let i = self.0.len();
        self.0.push(i);
        i
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn connect(&mut self, a: usize, b: usize) -> Result<(), String> {
        let (i, j) = (self.root(a), self.root(b));
        if i == j {
            return Err("slits divide the face. Define separate faces or a hole".into());
        }
        self.0[i] = j;
        Ok(())
    }
}

pub(super) fn validate(
    sheet: &Part,
    faces: &[Face],
    free: &[Edge],
    limit: usize,
) -> Result<Vec<Edge>, String> {
    let mut graph = Forest::default();
    let mut rings = BTreeMap::new();
    let mut segments = Vec::new();
    for (name, path) in &sheet.tracks {
        if name == "cut" {
            return Err("cut is reserved for derived through cuts".into());
        }
        if name != "slit" {
            continue;
        }
        let edges = lines(path)?;
        if segments.len() + edges.len() > limit {
            return Err("slit budget exceeded".into());
        }
        if path.closed || path.start == edges.last().unwrap().1 {
            return Err("a slit must be an open path".into());
        }
        let f = faces
            .iter()
            .position(|face| material(face, mid(edges[0])))
            .ok_or("slit lies outside the sheet")?;
        for (i, &e) in edges.iter().enumerate() {
            let segment = graph.add();
            if !material(&faces[f], mid(e)) {
                return Err("slit crosses multiple faces".into());
            }
            for (r, ring) in faces[f].iter().enumerate() {
                let mut touched = BTreeSet::new();
                for &boundary in ring {
                    match contact(e, boundary) {
                        Contact::None => continue,
                        Contact::Point if i == 0 && contains(boundary, e.0) => {
                            touched.insert(e.0);
                        }
                        Contact::Point if i + 1 == edges.len() && contains(boundary, e.1) => {
                            touched.insert(e.1);
                        }
                        _ => {
                            return Err(
                                "slit touches or crosses a face boundary away from its endpoints"
                                    .into(),
                            );
                        }
                    }
                }
                for p in touched {
                    if !free.iter().any(|edge| contains(*edge, p)) {
                        return Err("slit endpoint lies inside a joint".into());
                    }
                    let id = *rings.entry((f, r)).or_insert_with(|| graph.add());
                    graph.connect(segment, id)?;
                }
            }
            segments.push((f, segment, e));
        }
    }

    // Several slits can meet at the very same point. Register one vertex for
    // that intersection, even when it is not on the nanometre grid.
    let mut crossings = BTreeMap::<(usize, Crossing), BTreeSet<usize>>::new();
    for (i, &(f, id, e)) in segments.iter().enumerate() {
        for &(g, other, b) in &segments[..i] {
            if f != g {
                continue;
            }
            let point = match contact(e, b) {
                Contact::None => continue,
                Contact::Overlap => return Err("slits overlap".into()),
                Contact::Point => {
                    let p = [e.0, e.1, b.0, b.1]
                        .into_iter()
                        .find(|p| contains(e, *p) && contains(b, *p))
                        .unwrap();
                    (
                        BigRational::from_integer(p.0.into()),
                        BigRational::from_integer(p.1.into()),
                    )
                }
                Contact::Cross => junction(e, b),
            };
            crossings.entry((f, point)).or_default().extend([id, other]);
            if crossings.len() > 32768 {
                return Err("slit intersection budget exceeded".into());
            }
        }
    }
    for group in crossings.into_values() {
        let vertex = graph.add();
        for segment in group {
            graph.connect(vertex, segment)?;
        }
    }
    Ok(segments.into_iter().map(|(_, _, edge)| edge).collect())
}
