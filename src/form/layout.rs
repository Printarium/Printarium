//! Develop axis-aligned rectangles. Keep the two half-bands in the incident
//! regions so the common boundary is still the unique crease centerline.
use crate::{
    ir::{Blank, Part, Path, Point, Region, Segment},
    topology,
};
use std::sync::Arc;

type XY = [i128; 2];
fn xy((x, y): Point) -> XY {
    [x.into(), y.into()]
}
fn point([x, y]: XY) -> Result<Point, String> {
    let narrow = |v| i64::try_from(v).map_err(|_| "unfolded coordinate overflow".to_owned());
    Ok((narrow(x)?, narrow(y)?))
}

// Sides are numbered in boundary order, starting at the bottom.
const OUT: [XY; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];
struct Panel {
    lo: XY,
    hi: XY,
    trims: [Option<i128>; 4],
    tabs: [Vec<(i128, i128, i128)>; 4],
}

impl Panel {
    fn read(face: &Region) -> Result<Self, String> {
        let err =
            "form.develop requires axis-aligned rectangles. Use form.fold for a custom dieline";
        let [p] = face.as_slice() else {
            return Err(err.into());
        };
        let mut lo = xy(p.start);
        let mut hi = lo;
        let mut prev = p.start;
        for seg in &p.segments {
            let Segment::Line(q) = *seg else {
                return Err(err.into());
            };
            if prev.0 != q.0 && prev.1 != q.1 {
                return Err(err.into());
            }
            for i in 0..2 {
                lo[i] = lo[i].min(xy(q)[i]);
                hi[i] = hi[i].max(xy(q)[i]);
            }
            prev = q;
        }
        if !p.closed
            || p.segments.len() != 3 + usize::from(prev == p.start)
            || (prev.0 != p.start.0 && prev.1 != p.start.1)
        {
            return Err(err.into());
        }
        Ok(Self {
            lo,
            hi,
            trims: [None; 4],
            tabs: Default::default(),
        })
    }
    fn trim(&mut self, side: usize, s: i128) -> Result<(), String> {
        if self.trims[side].replace(s).is_some_and(|t| s != t) {
            return Err(
                "bend setbacks differ on the same side. Use form.fold to specify the layout".into(),
            );
        }
        Ok(())
    }
    fn inset(&mut self) -> Result<(), String> {
        let [bottom, right, top, left] = self.trims.map(Option::unwrap_or_default);
        self.lo[0] += left;
        self.lo[1] += bottom;
        self.hi[0] -= right;
        self.hi[1] -= top;
        if (0..2).any(|i| self.lo[i] >= self.hi[i]) {
            return Err("bend setbacks consume the entire face".into());
        }
        Ok(())
    }
    fn region(mut self, offset: XY) -> Result<Region, String> {
        let mut pts = Vec::new();
        for (side, normal) in OUT.into_iter().enumerate() {
            let along = side % 2;
            let across = 1 - along;
            let (first, last) = if side < 2 {
                (self.lo[along], self.hi[along])
            } else {
                (self.hi[along], self.lo[along])
            };
            let mut push = |u, d| -> Result<(), String> {
                let mut p = offset;
                p[along] += u;
                p[across] += if normal[across] > 0 {
                    self.hi[across] + d
                } else {
                    self.lo[across] - d
                };
                pts.push(point(p)?);
                Ok(())
            };
            push(first, 0)?;
            let tabs = &mut self.tabs[side];
            tabs.sort_unstable();
            if tabs.windows(2).any(|w| w[0].1 >= w[1].0) {
                return Err(
                    "adjacent bend ends touch. Split the face into separate regions".into(),
                );
            }
            if side >= 2 {
                tabs.reverse();
            }
            for &(lo, hi, d) in tabs.iter() {
                let (a, b) = if side < 2 { (lo, hi) } else { (hi, lo) };
                if a != first {
                    push(a, 0)?;
                }
                push(a, d)?;
                push(b, d)?;
                if b != last {
                    push(b, 0)?;
                }
            }
        }
        Ok(vec![Arc::new(Path {
            start: pts[0],
            segments: pts.into_iter().skip(1).map(Segment::Line).collect(),
            closed: true,
        })])
    }
}

pub(super) fn apply(blank: Blank, trims: &[i64], relief: bool) -> Result<Blank, String> {
    let mut panels = blank
        .faces
        .iter()
        .map(Panel::read)
        .collect::<Result<Vec<_>, _>>()?;
    let mut sheet = Part {
        faces: blank.faces,
        joints: blank.joints,
        material: blank.material,
        ..Default::default()
    };
    let top = topology::resolve(&sheet)?;
    let mut spans = Vec::with_capacity(sheet.joints.len());
    for (id, j) in sheet.joints.iter().enumerate() {
        let &[(a, b)] = top.axes[id].as_slice() else {
            return Err("a rectangular joint requires a single shared edge".into());
        };
        let side = if a.0 < b.0 {
            0
        } else if a.1 < b.1 {
            1
        } else if a.0 > b.0 {
            2
        } else {
            3
        };
        let s = i128::from(trims[id]);
        let width = i128::from(sheet.material.widths[id]);
        panels[j.a].trim(side, s)?;
        panels[j.b].trim((side + 2) % 4, s)?;
        let span = [a.min(b), a.max(b)].map(|p| xy(p)[side % 2]);
        let delta = OUT[side].map(|n| n * (width - 2 * s));
        spans.push((side, span, width / 2, delta));
    }
    let mut shift = vec![[0, 0]; panels.len()];
    let step = |origin: XY, from: usize, id: usize| -> XY {
        let sign = if sheet.joints[id].a == from { 1 } else { -1 };
        let (_, _, _, delta) = spans[id];
        std::array::from_fn(|i| origin[i] + sign * delta[i])
    };
    for &(a, b, id) in &top.tree {
        shift[b] = step(shift[a], a, id);
    }
    for &(a, b, id) in &top.cycles {
        if step(shift[a], a, id) != shift[b] {
            return Err(format!(
                "unfolded loop has conflicting offsets at faces {a} and {b}"
            ));
        }
    }
    for panel in &mut panels {
        panel.inset()?;
    }
    for (j, (side, [start, end], d, _)) in sheet.joints.iter().zip(spans) {
        let k = side % 2;
        let lo = start.max(panels[j.a].lo[k]).max(panels[j.b].lo[k]);
        let hi = end.min(panels[j.a].hi[k]).min(panels[j.b].hi[k]);
        if lo >= hi {
            return Err(format!(
                "joint {}–{} loses its shared edge after setback",
                j.a, j.b
            ));
        }
        if !relief && (lo != start || hi != end) {
            return Err(format!(
                "joint {}–{} needs corner relief. Set corners to relief or specify the dieline",
                j.a, j.b
            ));
        }
        if d > 0 {
            panels[j.a].tabs[side].push((lo, hi, d));
            panels[j.b].tabs[(side + 2) % 4].push((lo, hi, d));
        }
    }
    sheet.faces.clear();
    let mut offsets = blank.offsets;
    for (id, (panel, s)) in panels.into_iter().zip(shift).enumerate() {
        offsets[id] = point(s)?;
        sheet.faces.push(panel.region(s)?);
    }
    topology::resolve(&sheet).map_err(|e| format!("invalid material after unfolding: {e}"))?;
    Ok(Blank {
        names: Default::default(),
        faces: sheet.faces,
        joints: sheet.joints,
        material: sheet.material,
        offsets,
    })
}
