//! Vector PDF translation of the restricted usvg tree. Child coordinates stay
//! local so non-uniform transforms also affect strokes, dashes and clipping.
use super::Svg;
use crate::graphics::{Transform, mm, srgb};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::fmt::Write;
use usvg::tiny_skia_path::{PathSegment, Point};
use usvg::{FillRule, Group, LineCap, LineJoin, Node, Paint, Path};

impl Svg {
    pub fn embed(&self, dst: &mut Document) -> Result<ObjectId, String> {
        let rgb = srgb(dst)?;
        let mut renderer = Renderer { dst, rgb };
        let mut content = Content::default();
        content.matrix(self.to_mm());
        renderer.group(self.tree.root(), &mut content)?;
        let (w, h) = mm(self.size);
        Ok(renderer.form(content, [0., 0., w, h]))
    }
}

struct Renderer<'a> {
    dst: &'a mut Document,
    rgb: Object,
}

#[derive(Default)]
struct Content {
    ops: String,
    states: Dictionary,
    forms: Dictionary,
}

impl Renderer<'_> {
    fn form(&mut self, stream: Content, bbox: [f64; 4]) -> ObjectId {
        let resources = dictionary! {
            "ColorSpace" => dictionary! { "RGB" => self.rgb.clone() },
            "ExtGState" => stream.states,
            "XObject" => stream.forms,
        };
        let dict = dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => Object::Array(bbox.map(Object::from).to_vec()),
            "Resources" => resources,
            "Group" => dictionary! { "S" => "Transparency", "I" => true, "CS" => self.rgb.clone() },
        };
        self.dst
            .add_object(Stream::new(dict, stream.ops.into_bytes()))
    }

    fn group(&mut self, group: &Group, out: &mut Content) -> Result<(), String> {
        out.ops.push_str("q\n");
        let t = group.transform();
        if !t.is_identity() {
            out.matrix([t.sx, t.ky, t.kx, t.sy, t.tx, t.ty].map(f64::from));
        }
        let bounds = group.layer_bounding_box();
        let bbox = [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()].map(f64::from);
        let mut mask = None;
        if let Some(clip) = group.clip_path() {
            if clip.root().children().len() == 1 {
                write_clip(clip.root(), clip.transform(), &mut out.ops, false)?;
            } else {
                // SVG clips use the union of independently filled silhouettes.
                // Combining subpaths under one W or W* could cancel overlaps.
                let mut silhouettes = Content::default();
                write_clip(clip.root(), clip.transform(), &mut silhouettes.ops, true)?;
                mask = Some(self.form(silhouettes, bbox));
            }
        }

        let alpha = group.opacity().get();
        if alpha < 1.0 || mask.is_some() {
            // Paint children into an isolated transparency group before applying
            // the group's opacity or mask once to the entire result.
            let mut child = Content::default();
            self.children(group, &mut child)?;
            let id = self.form(child, bbox);
            out.state(alpha, alpha, mask);
            let name = format!("F{}", out.forms.len());
            writeln!(out.ops, "/{name} Do").unwrap();
            out.forms.set(name, id);
        } else {
            self.children(group, out)?;
        }
        out.ops.push_str("Q\n");
        Ok(())
    }

    fn children(&mut self, group: &Group, out: &mut Content) -> Result<(), String> {
        for node in group.children() {
            match node {
                Node::Group(g) => self.group(g, out)?,
                Node::Path(p) if p.is_visible() => out.draw(p)?,
                Node::Path(_) => {}
                _ => return Err("SVG contains an unsupported non-vector node".into()),
            }
        }
        Ok(())
    }
}

impl Content {
    fn matrix(&mut self, [a, b, c, d, x, y]: Transform) {
        writeln!(self.ops, "{a} {b} {c} {d} {x} {y} cm").unwrap();
    }

    fn state(&mut self, fill: f32, stroke: f32, mask: Option<ObjectId>) {
        if fill == 1. && stroke == 1. && mask.is_none() {
            return;
        }
        let mut dict = dictionary! { "ca"=>fill, "CA"=>stroke };
        if let Some(id) = mask {
            dict.set("SMask", dictionary! { "S"=>"Alpha", "G"=>id });
        }
        let name = format!("A{}", self.states.len());
        writeln!(self.ops, "/{name} gs").unwrap();
        self.states.set(name, dict);
    }

    fn color(&mut self, paint: &Paint, stroke: bool) -> Result<(), String> {
        let Paint::Color(c) = paint else {
            return Err("SVG fills and strokes must use solid colors".into());
        };
        let [r, g, b] = [c.red, c.green, c.blue].map(|v| f64::from(v) / 255.);
        let (space, paint) = if stroke { ("CS", "SCN") } else { ("cs", "scn") };
        writeln!(self.ops, "/RGB {space} {r} {g} {b} {paint}").unwrap();
        Ok(())
    }

    fn draw(&mut self, p: &Path) -> Result<(), String> {
        let fill = p.fill();
        let stroke = p.stroke();
        self.ops.push_str("q\n");
        self.state(
            fill.map_or(1., |f| f.opacity().get()),
            stroke.map_or(1., |s| s.opacity().get()),
            None,
        );
        if let Some(f) = fill {
            self.color(f.paint(), false)?;
        }
        if let Some(s) = stroke {
            self.color(s.paint(), true)?;
            let cap = match s.linecap() {
                LineCap::Butt => 0,
                LineCap::Round => 1,
                LineCap::Square => 2,
            };
            let join = match s.linejoin() {
                LineJoin::Miter => 0,
                LineJoin::Round => 1,
                LineJoin::Bevel => 2,
                LineJoin::MiterClip => {
                    return Err("cannot preserve this SVG stroke join in PDF".into());
                }
            };
            writeln!(
                self.ops,
                "{} w {cap} J {join} j {} M",
                s.width().get(),
                s.miterlimit().get()
            )
            .unwrap();
            if let Some(dashes) = s.dasharray() {
                let period = dashes.iter().map(|v| f64::from(*v)).sum::<f64>();
                if period > 0. {
                    self.ops.push('[');
                    for dash in dashes {
                        write!(self.ops, " {dash}").unwrap();
                    }
                    let phase = f64::from(s.dashoffset()).rem_euclid(period);
                    writeln!(self.ops, "] {phase} d").unwrap();
                }
            }
        }
        write_path(&mut self.ops, p, usvg::Transform::identity())?;
        let op = match (fill.map(|f| f.rule()), stroke.is_some()) {
            (Some(FillRule::EvenOdd), true) => "B*",
            (Some(FillRule::EvenOdd), false) => "f*",
            (Some(FillRule::NonZero), true) => "B",
            (Some(FillRule::NonZero), false) => "f",
            (None, true) => "S",
            (None, false) => "n",
        };
        writeln!(self.ops, "{op}\nQ").unwrap();
        Ok(())
    }
}

fn write_clip(
    group: &Group,
    parent: usvg::Transform,
    ops: &mut String,
    mask: bool,
) -> Result<(), String> {
    let transform = parent.pre_concat(group.transform());
    for node in group.children() {
        match node {
            Node::Group(g) => write_clip(g, transform, ops, mask)?,
            Node::Path(p) => {
                write_path(ops, p, transform)?;
                let even = p.fill().is_some_and(|f| f.rule() == FillRule::EvenOdd);
                ops.push_str(match (mask, even) {
                    (false, true) => "W* n\n",
                    (false, false) => "W n\n",
                    (true, true) => "f*\n",
                    (true, false) => "f\n",
                });
            }
            _ => return Err("SVG clipping requires paths".into()),
        }
    }
    Ok(())
}

fn write_path(ops: &mut String, path: &Path, transform: usvg::Transform) -> Result<(), String> {
    let map = |mut p: Point| {
        transform.map_point(&mut p);
        if !p.x.is_finite() || !p.y.is_finite() {
            return Err("SVG path coordinate overflow");
        }
        Ok((f64::from(p.x), f64::from(p.y)))
    };
    let mut current = (0., 0.);
    let mut start = current;
    for seg in path.data().segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                let (x, y) = map(p)?;
                writeln!(ops, "{x} {y} m").unwrap();
                current = (x, y);
                start = current;
            }
            PathSegment::LineTo(p) => {
                let (x, y) = map(p)?;
                writeln!(ops, "{x} {y} l").unwrap();
                current = (x, y);
            }
            PathSegment::CubicTo(a, b, c) => {
                let (x1, y1) = map(a)?;
                let (x2, y2) = map(b)?;
                let (x, y) = map(c)?;
                writeln!(ops, "{x1} {y1} {x2} {y2} {x} {y} c").unwrap();
                current = (x, y);
            }
            PathSegment::QuadTo(a, b) => {
                let (u, v) = map(a)?;
                let (x, y) = map(b)?;
                let (x1, y1) = ((current.0 + 2. * u) / 3., (current.1 + 2. * v) / 3.);
                let (x2, y2) = ((x + 2. * u) / 3., (y + 2. * v) / 3.);
                writeln!(ops, "{x1} {y1} {x2} {y2} {x} {y} c").unwrap();
                current = (x, y);
            }
            PathSegment::Close => {
                ops.push_str("h\n");
                current = start;
            }
        }
    }
    Ok(())
}
