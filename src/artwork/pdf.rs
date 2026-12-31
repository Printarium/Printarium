//! A side is written once in its reading coordinates. The back transform
//! affects the material clip and the cutter overlay, never the artwork.
use super::{
    Frame, color,
    geometry::{Bounds, concat, extent, trace},
};
use crate::graphics::{Resources, matrix, reflection};
use crate::ir::{Color, Graphic, Layer, Part};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, content::Content, dictionary};
use std::{collections::HashMap, fmt::Write, sync::Arc};

const PT: f64 = 72. / 25.4;
fn array(a: Bounds) -> Object {
    Object::Array(a.map(Object::from).to_vec())
}

#[derive(Default)]
struct Canvas {
    ops: String,
    forms: Dictionary,
    colors: Dictionary,
    states: Dictionary,
}
impl Canvas {
    fn finish(mut self, pass: Pass<'_>) -> (String, Dictionary) {
        if !matches!(pass, Pass::Plate(_)) {
            self.states.set(
                "Over",
                dictionary! {"Type"=>"ExtGState","OP"=>true,"op"=>true,"OPM"=>0},
            );
        }
        (
            self.ops,
            dictionary! {"XObject"=>self.forms,"ExtGState"=>self.states,"ColorSpace"=>self.colors},
        )
    }
    fn draw(&mut self, id: ObjectId) {
        let name = format!("F{}", id.0);
        self.forms.set(name.as_str(), id);
        writeln!(self.ops, "/{name} Do").unwrap();
    }
}
#[derive(Clone, Copy)]
pub(super) enum Pass<'a> {
    Ink,
    Mask,
    Plate(&'a str),
}

struct Painter<'a> {
    doc: &'a mut Document,
    assets: &'a Resources,
    rgb: Object,
    cache: HashMap<Arc<Graphic>, ObjectId>,
    pass: Pass<'a>,
}

impl Painter<'_> {
    fn paint(
        &mut self,
        c: &mut Canvas,
        color: &Color,
        stroke: bool,
        overprint: bool,
    ) -> Result<String, String> {
        let Pass::Plate(name) = self.pass else {
            return color::paint(self.doc, &mut c.colors, &self.rgb, color, stroke, overprint);
        };
        let Color::Tints(parts) = color else {
            return Err("appearance color has no ink separation".into());
        };
        // Omitted and explicitly cleared inks differ only under overprint.
        let value = parts.iter().find(|(ink, _)| ink.name == name);
        if overprint && value.is_none() {
            return Ok(String::new());
        }
        let gray = 1. - value.map_or(0., |(_, v)| *v);
        Ok(format!("{gray:.10} {}\n", if stroke { "G" } else { "g" }))
    }

    fn layer(&mut self, c: &mut Canvas, layer: &Layer) -> Result<(), String> {
        c.ops.push_str("q\n");
        match layer {
            Layer::Fill {
                region,
                color,
                overprint,
            } => {
                let set = self.paint(c, color, false, *overprint)?;
                if !set.is_empty() {
                    c.ops.push_str(&set);
                    for p in region {
                        trace(&mut c.ops, p);
                    }
                    c.ops.push_str("f*\n");
                }
            }
            Layer::Stroke {
                path,
                color,
                width,
                overprint,
            } => {
                let set = self.paint(c, color, true, *overprint)?;
                if !set.is_empty() {
                    writeln!(c.ops, "{set}{:.8} w 0 J 1 j", *width as f64 / 1e6).unwrap();
                    trace(&mut c.ops, path);
                    c.ops.push_str("S\n");
                }
            }
            Layer::Resource(g) => {
                let id = if let Some(id) = self.cache.get(g) {
                    *id
                } else {
                    let id = self.assets.get(g)?.embed(self.doc)?;
                    if let Pass::Plate(name) = self.pass {
                        super::plate_form::project(self.doc, id, name)
                            .map_err(|e| format!("{}: {e}", g.file.display()))?;
                    }
                    self.cache.insert(g.clone(), id);
                    id
                };
                c.draw(id);
            }
            Layer::Bleed { layer, .. } => self.layer(c, layer)?,
            Layer::Transform(m, child) => {
                concat(&mut c.ops, matrix(*m));
                self.layer(c, child)?;
            }
            Layer::Clip(region, child) => {
                for p in region {
                    trace(&mut c.ops, p);
                }
                c.ops.push_str("W* n\n");
                self.layer(c, child)?;
            }
            Layer::Group { layers, opacity } => {
                if *opacity == 1. {
                    for child in layers {
                        self.layer(c, child)?;
                    }
                } else if *opacity > 0. && !layers.is_empty() {
                    let bounds = extent(layers, self.assets, [0.; 4])?;
                    let id = self.form(layers, bounds, false)?;
                    let name = format!("G{}", id.0);
                    c.states.set(
                        name.as_str(),
                        dictionary! {"Type"=>"ExtGState","ca"=>*opacity,"CA"=>*opacity},
                    );
                    writeln!(c.ops, "/{name} gs").unwrap();
                    c.draw(id);
                }
            }
        }
        c.ops.push_str("Q\n");
        if c.ops.len() > 64 * 1024 * 1024 {
            return Err("artwork content stream exceeds the size limit".into());
        }
        Ok(())
    }
    fn form(
        &mut self,
        layers: &[Arc<Layer>],
        bbox: Bounds,
        isolated: bool,
    ) -> Result<ObjectId, String> {
        let mut child = Canvas::default();
        for layer in layers {
            self.layer(&mut child, layer)?;
        }
        let (ops, resources) = child.finish(self.pass);
        let dict = dictionary! {"Type"=>"XObject","Subtype"=>"Form","BBox"=>array(bbox),"Resources"=>resources,
        "Group"=>dictionary!{"S"=>"Transparency","I"=>isolated,"K"=>false}};
        Ok(self.doc.add_object(Stream::new(dict, ops.into_bytes())))
    }
    fn mask(&mut self, c: &mut Canvas, layers: &[Arc<Layer>], bbox: Bounds) -> Result<(), String> {
        let form = self.form(layers, bbox, true)?;
        let group = self
            .doc
            .get_object_mut(form)
            .and_then(Object::as_stream_mut)
            .and_then(|s| s.dict.get_mut(b"Group"))
            .and_then(Object::as_dict_mut)
            .map_err(|e| e.to_string())?;
        group.set("CS", self.rgb.clone());
        c.states.set(
            "Coverage",
            dictionary! {"Type"=>"ExtGState","SMask"=>dictionary!{"S"=>"Alpha","G"=>form}},
        );
        let [x, y, r, t] = bbox;
        writeln!(
            c.ops,
            "/Coverage gs 0 g {x:.9} {y:.9} {:.9} {:.9} re f",
            r - x,
            t - y
        )
        .unwrap();
        Ok(())
    }
}

pub(super) fn page(
    part: &Part,
    layers: &[Arc<Layer>],
    assets: &Resources,
    frame: Frame,
    overlay: Option<&[u8]>,
    pass: Pass<'_>,
) -> Result<Vec<u8>, String> {
    let [x, y, r, t] = frame.media;
    let (w, h) = ((r - x) * PT, (t - y) * PT);
    if w > 14400. || h > 14400. || w <= 0. || h <= 0. {
        return Err("artwork page size exceeds the PDF limit".into());
    }
    let [l, b, u, v] = super::geometry::material(frame.paper);
    let trim = [(l - x) * PT, (b - y) * PT, (u - x) * PT, (v - y) * PT];

    let mut doc = if let Some(bytes) = overlay {
        Document::load_mem(bytes).map_err(|e| e.to_string())?
    } else {
        Document::with_version("1.7")
    };
    let rgb = crate::graphics::srgb(&mut doc)?;
    let mut painter = Painter {
        doc: &mut doc,
        assets,
        rgb,
        cache: HashMap::new(),
        pass,
    };
    let mut canvas = Canvas::default();
    canvas.ops.push_str("q\n");
    concat(&mut canvas.ops, [PT, 0., 0., PT, -x * PT, -y * PT]);
    if frame.clip {
        let flip = reflection(frame.paper);
        if frame.side.is_reverse() {
            concat(&mut canvas.ops, flip);
        }
        for face in &part.faces {
            for ring in face {
                trace(&mut canvas.ops, ring);
            }
        }
        canvas.ops.push_str("W* n\n");
        if frame.side.is_reverse() {
            concat(&mut canvas.ops, flip);
        }
    }
    if frame.paper_white {
        writeln!(
            canvas.ops,
            "1 g {x:.9} {y:.9} {:.9} {:.9} re f",
            r - x,
            t - y
        )
        .unwrap();
    }
    if matches!(pass, Pass::Mask) {
        painter.mask(&mut canvas, layers, frame.media)?;
    } else {
        for layer in layers {
            painter.layer(&mut canvas, layer)?;
        }
    }
    canvas.ops.push_str("Q\n");
    let (mut ops, mut resources) = canvas.finish(pass);

    let page = if overlay.is_some() {
        let page = doc.get_pages()[&1];
        let dieline = doc.get_page_content(page);
        let props = doc
            .get_dictionary(page)
            .and_then(|p| p.get(b"Resources"))
            .and_then(Object::as_dict)
            .and_then(|d| d.get(b"Properties"))
            .map_err(|e| e.to_string())?;
        resources.set("Properties", props.clone());
        ops.push_str("q\n");
        if frame.side.is_reverse() {
            concat(&mut ops, [-1., 0., 0., 1., w, 0.]);
        }
        ops.push_str(std::str::from_utf8(&dieline).map_err(|e| e.to_string())?);
        ops.push_str("\nQ\n");
        page
    } else {
        let pages = doc.new_object_id();
        let page = doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages});
        doc.objects.insert(
            pages,
            dictionary! {"Type"=>"Pages","Count"=>1,"Kids"=>vec![page.into()]}.into(),
        );
        let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
        doc.trailer.set("Root", catalog);
        page
    };
    let id = doc.add_object(Stream::new(dictionary! {}, ops.as_bytes().to_vec()));
    let dict = doc.get_dictionary_mut(page).map_err(|e| e.to_string())?;
    dict.set("Resources", resources);
    dict.set("Contents", id);
    dict.set("TrimBox", array(trim));
    dict.set("MediaBox", array([0., 0., w, h]));
    if !frame.clip {
        let bleed = assets
            .source_boxes(layers, frame.paper)
            .map_or([0., 0., w, h], |page| {
                let [l, b, u, v] = super::geometry::material(page.bleed);
                [(l - x) * PT, (b - y) * PT, (u - x) * PT, (v - y) * PT]
            });
        dict.set("BleedBox", array(bleed));
    }
    doc.prune_objects();
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).map_err(|e| e.to_string())?;
    verify(&bytes, &ops, trim, [0., 0., w, h])
        .map_err(|e| format!("could not verify the exported artwork: {e}"))?;
    Ok(bytes)
}

fn verify(
    bytes: &[u8],
    ops: &str,
    trim: Bounds,
    media: Bounds,
) -> Result<(), Box<dyn std::error::Error>> {
    let d = Document::load_mem(bytes)?;
    let pages = d.get_pages();
    if pages.len() != 1 {
        return Err("expected a single artwork page".into());
    }
    let id = pages[&1];
    let p = d.get_dictionary(id)?;
    for (key, expected) in [
        (b"TrimBox".as_slice(), trim),
        (b"MediaBox".as_slice(), media),
    ] {
        let actual = p.get(key)?.as_array()?;
        if actual.len() != 4 {
            return Err("invalid PDF page box".into());
        }
        for (a, b) in actual.iter().zip(expected) {
            if (a.as_float_f64()? - b).abs() > 0.002 * PT {
                return Err("PDF page box differs from the design dimensions".into());
            }
        }
    }
    let data = d.get_page_content(id);
    if data.trim_ascii() != ops.as_bytes().trim_ascii() {
        return Err("exported artwork stream differs from the original".into());
    }
    let resources = p.get(b"Resources")?.as_dict()?;
    for op in Content::decode(&data)?.operations {
        let key = match op.operator.as_str() {
            "Do" => b"XObject".as_slice(),
            "gs" => b"ExtGState".as_slice(),
            "cs" | "CS" => b"ColorSpace".as_slice(),
            _ => continue,
        };
        let name = op
            .operands
            .first()
            .ok_or("drawing operator requires a resource name")?
            .as_name()?;
        resources.get(key)?.as_dict()?.get_deref(name, &d)?;
    }
    Ok(())
}
