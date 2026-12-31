//! PF material constructors. All downstream consumers see the same developed regions.
use crate::ir::{Blank, Link, Material, Point, Region};
use std::collections::{HashMap, HashSet};
mod layout;

impl Blank {
    pub fn point(&self, face: usize, p: Point) -> Result<Point, String> {
        let &(x, y) = self.offsets.get(face).ok_or("face index out of bounds")?;
        Ok((
            p.0.checked_add(x).ok_or("unfolded coordinate overflow")?,
            p.1.checked_add(y).ok_or("unfolded coordinate overflow")?,
        ))
    }
}

pub(crate) fn radians(angle: i64) -> f64 {
    (angle as f64 / 1e6).to_radians()
}

pub(crate) fn bend_fits(width: i64, angle: i64, thickness: i64) -> bool {
    angle == 0
        || (width == 0 && thickness == 0)
        || (angle.unsigned_abs() <= 180_000_000
            && width as f64 > radians(angle).abs() * thickness as f64 / 2.)
}

fn pair(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

pub fn fold(
    faces: Vec<Region>,
    links: Vec<Link>,
    thickness: i64,
    radius: i64,
) -> Result<Blank, String> {
    if faces.is_empty() {
        return Err("a sheet needs at least one face".into());
    }
    if thickness < 0 || radius < 0 {
        return Err("material thickness and inner bend radius must be nonnegative".into());
    }
    let mut pairs = HashSet::new();
    let mut widths = Vec::with_capacity(links.len());
    let mut joints = Vec::with_capacity(links.len());
    let neutral = radius as f64 + 0.5 * thickness as f64;
    for Link { joint, width } in links {
        let (a, b) = pair(joint.a, joint.b);
        if a == b || b >= faces.len() {
            return Err("joint refers to a missing face or to the same face twice".into());
        }
        if !pairs.insert((a, b)) {
            return Err("duplicate joint".into());
        }
        let angle = radians(joint.angle).abs();
        let band = match width {
            Some(w) if w <= 0 => return Err("explicit bend width must be positive".into()),
            Some(w) => w,
            None if neutral == 0. || angle == 0. => 0,
            None => {
                if radius == 0 {
                    return Err(format!(
                        "joint {a}–{b} requires a positive inner bend radius for thick material"
                    ));
                }
                let half = (neutral * angle / 2.).round_ties_even();
                if half < 1. || half >= (i64::MAX / 2) as f64 {
                    return Err("bend width is out of range in nanometers".into());
                }
                half as i64 * 2
            }
        };
        if !bend_fits(band, joint.angle, thickness) {
            return Err(format!(
                "joint {a}–{b} bends beyond 180° or is too narrow for a positive inner radius"
            ));
        }
        widths.push(band);
        joints.push(joint);
    }
    Ok(Blank {
        names: Default::default(),
        offsets: vec![(0, 0); faces.len()],
        faces,
        joints,
        material: Material {
            thickness,
            widths,
            ..Default::default()
        },
    })
}

pub fn develop(
    faces: Vec<Region>,
    links: Vec<Link>,
    thickness: i64,
    radius: i64,
    corners: &str,
) -> Result<Blank, String> {
    let neutral = radius as f64 + thickness as f64 * 0.5;
    let mut trims = Vec::with_capacity(links.len());
    for link in &links {
        let angle = radians(link.joint.angle).abs();
        if link.joint.angle.unsigned_abs() >= 180_000_000 {
            return Err("use form.fold for bends of 180° or more".into());
        }
        let r = match link.width {
            Some(w) if angle > 0. && w % 2 == 0 => w as f64 / angle,
            Some(_) => return Err("form.develop requires explicit bends to have a nonzero angle and an even width in nanometers".into()),
            None => neutral,
        };
        let tangent = if link.joint.angle.unsigned_abs() == 90_000_000 {
            1.
        } else {
            libm::tan(angle / 2.)
        };
        let trim = (r * tangent).round_ties_even();
        if trim >= i64::MAX as f64 {
            return Err("bend setback is out of range in nanometers".into());
        }
        trims.push(trim as i64);
    }
    let blank = fold(faces, links, thickness, radius)?;
    if !matches!(corners, "strict" | "relief") {
        return Err("corners must be strict or relief".into());
    }
    if blank.material.widths.iter().all(|&b| b == 0) {
        return Ok(blank);
    }
    layout::apply(blank, &trims, corners == "relief")
}

pub fn pose(blank: &Blank, angles: &[(usize, usize, i64)]) -> Result<Blank, String> {
    let mut ids: HashMap<_, _> = blank
        .joints
        .iter()
        .enumerate()
        .map(|(id, j)| (pair(j.a, j.b), Some(id)))
        .collect();
    let mut result = blank.clone();
    for &(a, b, angle) in angles {
        let slot = ids
            .get_mut(&pair(a, b))
            .ok_or("pose references faces without a joint")?;
        let id = slot.take().ok_or("duplicate joint pose")?;
        result.material.angles.insert(id, angle);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::Joint;
    fn link(width: Option<i64>) -> Link {
        Link {
            joint: Joint {
                a: 0,
                b: 1,
                angle: 90_000_000,
                mark: String::new(),
            },
            width,
        }
    }
    #[test]
    fn fixed_width_and_pose_are_independent() {
        let b = fold(vec![vec![]; 2], vec![link(None)], 400_000, 300_000).unwrap();
        assert_eq!(b.material.widths, [785398]);
        let flat = pose(&b, &[(1, 0, 0)]).unwrap();
        assert!(b.material.angles.is_empty());
        assert_eq!(flat.material.widths, b.material.widths);
        assert_eq!(flat.joints[0].angle, 90_000_000);
        assert_eq!(flat.material.angles[&0], 0);
        assert_eq!(b.point(1, (4, 5)).unwrap(), (4, 5));
        assert!(b.point(2, (0, 0)).is_err());
        assert!(pose(&b, &[(0, 1, 1), (1, 0, 0)]).is_err());
        assert!(pose(&b, &[(0, 2, 0)]).is_err());
    }
    #[test]
    fn only_valid_material_dimensions() {
        let build = |w, t, r| fold(vec![vec![]; 2], vec![link(w)], t, r);
        assert_eq!(build(None, 0, 0).unwrap().material.widths, [0]);
        assert_eq!(
            build(Some(800001), 400000, 0).unwrap().material.widths,
            [800001]
        );
        for args in [
            (None, -1, 1),
            (None, 1, -1),
            (None, 10, 0),
            (Some(0), 0, 0),
            (Some(5), 10, 0),
        ] {
            assert!(build(args.0, args.1, args.2).is_err());
        }
    }
}
