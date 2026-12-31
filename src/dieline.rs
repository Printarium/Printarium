//! One vector page per sheet. Keep geometry in nanometres up to this boundary.
use crate::ir::{Part, Point, Segment, Side};
use crate::topology;
use lopdf::{Dictionary, Document, Object, Stream, StringFormat, content::Content, dictionary};
use std::{collections::BTreeMap, fmt::Write};

const PT: f64 = 72. / 25_400_000.;
pub(crate) const PAD: f64 = 3_000_000. * PT;
type XY = (f64, f64);

struct Page {
    min: Point,
    size: XY,
}
impl Page {
    fn pt(&self, p: Point) -> XY {
        (
            ((p.0 as i128 - self.min.0 as i128) as f64) * PT + PAD,
            ((p.1 as i128 - self.min.1 as i128) as f64) * PT + PAD,
        )
    }
    fn path(&self, s: &mut String, start: Point, segments: &[Segment]) -> Result<(), String> {
        let mut point = start;
        let mut from = self.pt(start);
        writeln!(s, "{:.7} {:.7} m", from.0, from.1).unwrap();
        for seg in segments {
            let (x, y) = self.pt(seg.end());
            let (lo, hi) = topology::segment_bounds(point, seg)?;
            let (left, bottom) = self.pt(lo);
            let (right, top) = self.pt(hi);
            if left < 0. || bottom < 0. || right > self.size.0 || top > self.size.1 {
                return Err("finishing line extends beyond the dieline page".into());
            }
            match *seg {
                Segment::Line(_) => writeln!(s, "{x:.7} {y:.7} l").unwrap(),
                Segment::Cubic(a, b, _) => {
                    let (u, v) = self.pt(a);
                    let (w, z) = self.pt(b);
                    writeln!(s, "{u:.7} {v:.7} {w:.7} {z:.7} {x:.7} {y:.7} c").unwrap();
                }
                Segment::Arc { center, ccw, .. } => arc(s, from, (x, y), self.pt(center), ccw),
            }
            from = (x, y);
            point = seg.end();
        }
        s.push_str("S\n");
        Ok(())
    }
}

// PDF cubics use the exact supplied endpoints and the circular tangents at both ends.
pub(crate) fn arc(s: &mut String, from: XY, to: XY, (cx, cy): XY, ccw: bool) {
    use std::f64::consts::{PI, TAU};
    let r = libm::hypot(from.0 - cx, from.1 - cy);
    let start = libm::atan2(from.1 - cy, from.0 - cx);
    let end = libm::atan2(to.1 - cy, to.0 - cx);
    let mut sweep = (end - start).rem_euclid(TAU);
    if !ccw {
        sweep -= TAU;
    } else if from == to {
        sweep = TAU;
    }
    let pieces = (sweep.abs() / (PI / 8.)).ceil().max(1.) as i32;
    let step = sweep / f64::from(pieces);
    let tangent = 4. / 3. * libm::tan(step / 4.) * r;
    let mut p = from;
    for i in 0..pieces {
        let a = start + f64::from(i) * step;
        let b = a + step;
        let q = if i + 1 == pieces {
            to
        } else {
            (cx + r * libm::cos(b), cy + r * libm::sin(b))
        };
        writeln!(
            s,
            "{:.7} {:.7} {:.7} {:.7} {:.7} {:.7} c",
            p.0 - tangent * libm::sin(a),
            p.1 + tangent * libm::cos(a),
            q.0 + tangent * libm::sin(b),
            q.1 - tangent * libm::cos(b),
            q.0,
            q.1
        )
        .unwrap();
        p = q;
    }
}

pub fn pdf(sheet: &Part) -> Result<Vec<u8>, String> {
    from_topology(sheet, &topology::resolve(sheet)?)
}

pub(crate) fn from_topology(sheet: &Part, top: &topology::Topology) -> Result<Vec<u8>, String> {
    let ((w, h), paths) = paths(sheet, top)?;
    let (u, v) = (w - PAD, h - PAD);
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let mut props = Dictionary::new();
    let mut ids = vec![];
    let mut body = String::new();
    for (i, (key, geometry)) in paths.iter().enumerate() {
        let name = key.name;
        let caption = if name.is_ascii() {
            Object::string_literal(name.as_bytes())
        } else {
            Object::String(
                std::iter::once(0xfeff)
                    .chain(name.encode_utf16())
                    .flat_map(u16::to_be_bytes)
                    .collect(),
                StringFormat::Hexadecimal,
            )
        };
        let id = doc.add_object(dictionary! {"Type"=>"OCG","Name"=>caption});
        ids.push(Object::Reference(id));
        props.set(format!("P{i}"), id);
        let rgb = match key.name {
            "cut" => "0.82 0.1 0.14",
            "crease" => "0.06 0.28 0.73",
            _ => "0.06 0.52 0.29",
        };
        writeln!(body, "/OC /P{i} BDC\nq 0.25 w {rgb} RG\n{geometry}Q\nEMC").unwrap();
    }
    let count = ids.len();
    let stream = doc.add_object(Stream::new(dictionary! {}, body.as_bytes().to_vec()));
    let child = doc.add_object(dictionary! {
        "Type"=>"Page","Parent"=>pages,"Contents"=>stream,
        "Resources"=>dictionary!{"Properties"=>props,"ColorSpace"=>Dictionary::new()},
        "MediaBox"=>vec![0.into(),0.into(),w.into(),h.into()],
        "TrimBox"=>vec![PAD.into(),PAD.into(),u.into(),v.into()]
    });
    doc.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages","Count"=>1,"Kids"=>vec![child.into()]}.into(),
    );
    let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages,
    "OCProperties"=>dictionary!{"OCGs"=>ids.clone(),"D"=>dictionary!{"Order"=>ids}}});
    doc.trailer.set("Root", catalog);
    let mut bytes = vec![];
    doc.save_to(&mut bytes).map_err(|e| e.to_string())?;
    readback(&bytes, &body, [PAD, PAD, u, v], count)
        .map_err(|e| format!("dieline verification failed: {e}"))?;
    Ok(bytes)
}
fn readback(
    bytes: &[u8],
    source: &str,
    trim: [f64; 4],
    layers: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let doc = Document::load_mem(bytes)?;
    let pages = doc.get_pages();
    if pages.len() != 1 {
        return Err("unexpected page count".into());
    }
    let id = pages[&1];
    let page = doc.get_dictionary(id)?;
    let bbox = page.get(b"TrimBox")?.as_array()?;
    if bbox.len() != 4 {
        return Err("missing page box".into());
    }
    for (n, expected) in bbox.iter().zip(trim) {
        if (f64::from(n.as_float()?) - expected).abs() > 0.002 * 1_000_000. * PT {
            return Err("page dimensions differ beyond tolerance".into());
        }
    }
    let actual = doc.get_page_content(id);
    let ops = Content::decode(&actual)?.operations;
    if actual.trim_ascii() != source.as_bytes().trim_ascii()
        || ops.iter().filter(|op| op.operator == "BDC").count() != layers
        || !ops.iter().any(|op| op.operator == "S")
    {
        return Err("finishing lines differ from the original".into());
    }
    Ok(())
}

/// Distinct operations can share a display name, even on opposite sides.
#[derive(Clone, Copy, Debug, PartialOrd, Ord, PartialEq, Eq)]
pub(crate) struct LineKey<'a> {
    pub name: &'a str,
    pub op: Option<(Side, usize)>,
}
impl<'a> LineKey<'a> {
    fn material(name: &'a str) -> Self {
        Self { name, op: None }
    }
}

/// Coordinates on the padded sheet, in PDF points. Both writers consume the same paths.
pub(crate) fn paths<'a>(
    sheet: &'a Part,
    top: &'a topology::Topology,
) -> Result<(XY, BTreeMap<LineKey<'a>, String>), String> {
    let (min, max) = top.bounds;
    let mut page = Page {
        min,
        size: (0., 0.),
    };
    let (u, v) = page.pt(max);
    let (w, h) = (u + PAD, v + PAD);
    if w > 14_400. || h > 14_400. {
        return Err("dieline dimensions exceed the PDF page size limit".into());
    }
    page.size = (w, h);
    let mut paths: BTreeMap<LineKey<'_>, String> = BTreeMap::new();
    for &(a, b) in &top.cuts {
        page.path(
            paths.entry(LineKey::material("cut")).or_default(),
            a,
            &[Segment::Line(b)],
        )?;
    }
    for (name, a, b) in &top.marks {
        page.path(
            paths.entry(LineKey::material(name)).or_default(),
            *a,
            &[Segment::Line(*b)],
        )?;
    }
    for (a, seg) in &top.curve_cuts {
        page.path(
            paths.entry(LineKey::material("cut")).or_default(),
            *a,
            std::slice::from_ref(seg),
        )?;
    }
    for (name, a, seg) in &top.curve_marks {
        page.path(
            paths.entry(LineKey::material(name)).or_default(),
            *a,
            std::slice::from_ref(seg),
        )?;
    }
    let mut source = vec![None; sheet.tracks.len()];
    for side in Side::ALL {
        for (index, step) in sheet.plan(side).steps.iter().enumerate() {
            if let crate::ir::Process::Trace { tracks, .. } = &step.action {
                for slot in source
                    .get_mut(tracks.clone())
                    .ok_or("invalid trace reference")?
                {
                    if slot.replace((side, index)).is_some() {
                        return Err("ambiguous trace reference".into());
                    }
                }
            }
        }
    }
    for ((name, path), op) in sheet.tracks.iter().zip(source) {
        if name != "slit" {
            page.path(
                paths.entry(LineKey { name, op }).or_default(),
                path.start,
                &path.segments,
            )?;
        }
    }
    Ok(((w, h), paths))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_cannot_leave_the_page_between_endpoints() {
        let page = Page {
            min: (0, 0),
            size: (PAD * 4., PAD * 4.),
        };
        let mm = 1_000_000;
        let mut body = String::new();
        assert!(
            page.path(&mut body, (-4 * mm, 0), &[Segment::Line((0, 0))])
                .is_err()
        );
        for height in [10, 13] {
            let curve = Segment::Cubic((0, height * mm), (mm, height * mm), (mm, 0));
            assert_eq!(page.path(&mut body, (0, 0), &[curve]).is_ok(), height == 10);
        }
        let arc = Segment::Arc {
            center: (0, 0),
            to: (4 * mm, 0),
            ccw: true,
        };
        assert!(page.path(&mut body, (4 * mm, 0), &[arc]).is_err());
    }
}
