use super::{
    Item,
    pdf::{PT, boxes, pdf_err},
};
use crate::process::{PROCESS_NAMES, inferred, process_matches, technical_spot};
use crate::{
    artwork, dieline, graphics,
    ir::{Appearance, Ink, Layer, Process},
    pm::Mapping,
};
use lopdf::{Dictionary, Document, Object, Stream, dictionary, text_string};
use serde_json::{Value, json};
use std::{fmt::Write, sync::Arc};

#[derive(PartialEq)]
pub(super) struct Step {
    pub page: usize,
    pub origin: (f64, f64),
    pub name: String,
    pub ink: Ink,
    pub process: String,
    pub colorant: Option<String>,
    pub body: String,
    pub tool: bool,
}

impl Step {
    pub fn new(
        opt: &Mapping,
        recipe: &str,
        label: &str,
        ink: Option<&Ink>,
        tool: bool,
        body: String,
    ) -> Result<Self, String> {
        let process = opt
            .process
            .as_deref()
            .or_else(|| inferred(recipe, ink.map(|k| k.name.as_str())));
        let process = {
            let key = process.ok_or_else(|| format!("no process for {recipe}. Add map {recipe} process or select mask-pdf for a mask"))?;
            if !PROCESS_NAMES.contains(&key) {
                return Err(format!("unknown ISO 19593-1 process {key}"));
            }
            if !process_matches(key, recipe, tool) {
                return Err(format!(
                    "process {key} does not match the geometry of {recipe}"
                ));
            }
            key.to_owned()
        };
        let colorant = if process.starts_with("PlateMaking.") {
            let value = opt.colorant.as_deref().unwrap_or("Default");
            if matches!(value, "All" | "None") {
                return Err("reserved plate colorant".into());
            }
            Some(value.to_owned())
        } else if opt.colorant.is_some() {
            return Err("colorant is only valid for PlateMaking".into());
        } else {
            None
        };
        let name = opt.layer.as_deref().unwrap_or(label).to_string();
        let spot = opt
            .spot
            .as_deref()
            .or_else(|| ink.map(|k| k.name.as_str()))
            .unwrap_or_else(|| technical_spot(recipe, label));
        if matches!(spot, "All" | "None") || crate::ir::PROCESS.contains(&spot) {
            return Err(format!("reserved technical color {spot}"));
        }
        let rgb = match recipe {
            "cut" => [209, 26, 36],
            "crease" => [15, 71, 186],
            "qr" => [166, 49, 150],
            "varnish" => [0, 165, 195],
            _ => [15, 133, 74],
        };
        let alternate = ink
            .and_then(|k| k.alternate.clone())
            .unwrap_or(Appearance::Rgb(rgb));
        Ok(Self {
            page: 0,
            origin: (0., 0.),
            name,
            ink: Ink {
                name: spot.into(),
                alternate: Some(alternate),
            },
            process,
            colorant,
            body,
            tool,
        })
    }
    pub fn bind(&self, mut details: Value) -> Value {
        details["layer"] = json!(self.name);
        details["ink"] = json!(self.ink.name);
        details["process"] = json!(self.process);
        if let Some(c) = &self.colorant {
            details["colorant"] = json!(c);
        }
        details
    }
    fn metadata(&self) -> Dictionary {
        let process = self.process.as_str();
        let (group, kind) = process
            .split_once('.')
            .map_or((process, None), |(g, t)| (g, Some(t)));
        let mut meta = dictionary! {"GTS_ProcStepsGroup"=>group};
        if let Some(kind) = kind {
            meta.set("GTS_ProcStepsType", kind);
        }
        if let Some(c) = &self.colorant {
            meta.set("GTS_ProcStepsColorant", Object::Name(c.as_bytes().to_vec()));
        }
        meta
    }
}

// PF masks contain disjoint clipped cells. Write the level as a spot tint,
// without a transparency group or a grayscale knockout over the artwork.
pub(super) fn coverage(layers: &[Arc<Layer>], process: &str) -> Result<String, String> {
    fn draw(out: &mut String, layer: &Layer, tint: f64, process: &str) -> Result<(), String> {
        match layer {
            Layer::Group { layers, opacity } => {
                for l in layers {
                    draw(out, l, tint * opacity, process)?;
                }
            }
            Layer::Clip(region, child) => {
                if !matches!(process, "White" | "Varnish" | "Primer") {
                    return Err(format!(
                        "{process} needs explicit contours. Use closed paths or rectangular masks instead of clipping curves"
                    ));
                }
                out.push_str("q\n");
                for p in region {
                    artwork::trace(out, p);
                }
                out.push_str("W* n\n");
                draw(out, child, tint, process)?;
                out.push_str("Q\n");
            }
            Layer::Fill { region, .. } => {
                writeln!(out, "{tint:.10} scn").unwrap();
                for p in region {
                    artwork::trace(out, p);
                }
                out.push_str("f*\n");
            }
            _ => return Err("expected a coverage cell".into()),
        }
        Ok(())
    }
    let mut body = String::new();
    for layer in layers {
        draw(&mut body, layer, 1., process)?;
    }
    Ok(body)
}

pub(super) fn position(action: &Process) -> String {
    let Process::Place {
        frame_mm: [(x, y), (r, t)],
        angle_deg,
        ..
    } = *action
    else {
        unreachable!()
    };
    let mut out = String::new();
    let (s, c) = angle_deg.to_radians().sin_cos();
    artwork::concat(&mut out, [c, s, -s, c, (x + r) / 2., (y + t) / 2.]);
    writeln!(
        out,
        "0.1 w {:.9} {:.9} {:.9} {:.9} re S",
        (x - r) / 2.,
        (y - t) / 2.,
        r - x,
        t - y
    )
    .unwrap();
    out
}

fn group(
    doc: &mut Document,
    order: &mut Vec<Object>,
    name: &str,
    meta: Option<Dictionary>,
) -> Object {
    let mut ocg = dictionary! {"Type"=>"OCG","Name"=>text_string(name)};
    if let Some(data) = meta {
        ocg.set("GTS_Metadata", data);
    }
    let reference = Object::Reference(doc.add_object(ocg));
    order.push(reference.clone());
    reference
}

impl Item {
    fn steps_on(&self, page: usize) -> &[Step] {
        let first = self.steps.partition_point(|s| s.page < page);
        let last = self.steps.partition_point(|s| s.page <= page);
        &self.steps[first..last]
    }
}

pub(super) fn encode(item: &Item, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut doc = Document::load_mem(bytes).map_err(pdf_err)?;
    let rgb = graphics::srgb(&mut doc)?;
    let mut order = vec![];
    let artwork = (item.role == "layered").then(|| group(&mut doc, &mut order, "Artwork", None));
    let mut groups = std::collections::BTreeMap::new();
    let mut spots = std::collections::BTreeMap::new();
    for step in &item.steps {
        if artwork.is_some() && step.name == "Artwork" {
            return Err("reserved layer Artwork".into());
        }
        let attributes = (&step.process, &step.colorant, &step.ink);
        if spots
            .insert(step.ink.name.as_str(), attributes)
            .is_some_and(|old| old != attributes)
        {
            return Err(format!("conflicting technical ink {}", step.ink.name));
        }
        let stored = groups.entry(&step.name).or_insert_with(|| {
            (
                attributes,
                group(&mut doc, &mut order, &step.name, Some(step.metadata())),
            )
        });
        if stored.0 != attributes {
            return Err(format!("ambiguous layer {}", step.name));
        }
    }
    if item
        .pages
        .iter()
        .flat_map(|p| &p.inks)
        .any(|ink| spots.contains_key(ink.as_str()))
    {
        return Err("technical color collides with a print ink in the same file".into());
    }
    for (num, id) in doc.get_pages() {
        let page = num as usize - 1;
        let steps = item.steps_on(page);
        let [x, y, r, t] = boxes(&doc, id, b"TrimBox")?;
        // Reserve room for a stroke centred on the cut. Never enlarge bleed.
        if steps.iter().any(|s| s.tool) {
            let [l, b, u, v] = boxes(&doc, id, b"MediaBox")?;
            let pad = if item.margin.is_none() {
                3.
            } else {
                0.125 / PT
            };
            super::pdf::media(
                doc.get_dictionary_mut(id).map_err(pdf_err)?,
                [
                    l.min(x - pad),
                    b.min(y - pad),
                    u.max(r + pad),
                    v.max(t + pad),
                ],
            )?;
        }
        let mut props = Dictionary::new();
        let mut body = String::new();
        if let Some(ocg) = &artwork {
            props.set("Design", ocg.clone());
            body.push_str("/OC /Design BDC\n");
            body.push_str(
                std::str::from_utf8(&doc.get_page_content(id))
                    .map_err(|_| "expected an artwork command stream")?,
            );
            body.push_str("\nEMC\n");
        }
        let mut extra = Dictionary::new();
        for (i, step) in steps.iter().enumerate() {
            let key = format!("PS{i}");
            props.set(key.as_str(), groups[&step.name].1.clone());
            extra.set(key.as_str(), artwork::separation(&step.ink, &rgb)?);
            writeln!(
                body,
                "/OC /{key} BDC\nq /PSOver gs /{key} CS 1 SCN /{key} cs 1 scn"
            )
            .unwrap();
            if step.tool {
                let flip = item.pages[page].side.is_reverse();
                let dx = if flip {
                    r * PT + dieline::PAD
                } else {
                    x * PT - dieline::PAD
                };
                artwork::concat(
                    &mut body,
                    [
                        if flip { -1. } else { 1. },
                        0.,
                        0.,
                        1.,
                        dx,
                        y * PT - dieline::PAD,
                    ],
                );
                body.push_str("0.25 w\n");
            } else {
                artwork::concat(
                    &mut body,
                    [
                        PT,
                        0.,
                        0.,
                        PT,
                        (x - step.origin.0) * PT,
                        (y - step.origin.1) * PT,
                    ],
                );
            }
            body.push_str(&step.body);
            body.push_str("Q\nEMC\n");
        }
        let contents = doc.add_object(Stream::new(dictionary! {}, body.into_bytes()));
        let dict = doc.get_dictionary_mut(id).map_err(pdf_err)?;
        dict.set("Contents", contents);
        let res = dict
            .get_mut(b"Resources")
            .and_then(Object::as_dict_mut)
            .map_err(pdf_err)?;
        res.set("Properties", props);
        let colors = res
            .get_mut(b"ColorSpace")
            .and_then(Object::as_dict_mut)
            .map_err(pdf_err)?;
        for (k, v) in extra {
            colors.set(k, v);
        }
        let gs = res
            .get_mut(b"ExtGState")
            .and_then(Object::as_dict_mut)
            .map_err(pdf_err)?;
        gs.set(
            "PSOver",
            dictionary! {"Type"=>"ExtGState","OP"=>true,"op"=>true,"OPM"=>1},
        );
    }
    let config = dictionary! {"Name"=>text_string("Production"),"Order"=>order.clone()};
    doc.catalog_mut()
        .map_err(pdf_err)?
        .set("OCProperties", dictionary! {"OCGs"=>order,"D"=>config});
    doc.prune_objects();
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

// Check the completed file, including any renumbering or colour-space
// normalization made when the document was sealed for PDF/X.
pub(super) fn check(item: &Item, bytes: &[u8]) -> Result<(), String> {
    let doc = Document::load_mem(bytes).map_err(pdf_err)?;
    let pages = doc.get_pages();
    let groups = doc
        .catalog()
        .and_then(|d| d.get(b"OCProperties"))
        .and_then(Object::as_dict)
        .and_then(|d| d.get(b"OCGs"))
        .and_then(Object::as_array)
        .map_err(pdf_err)?;
    for (num, id) in &pages {
        for (i, step) in item.steps_on(*num as usize - 1).iter().enumerate() {
            let res = doc
                .get_dictionary(*id)
                .and_then(|d| d.get(b"Resources"))
                .and_then(Object::as_dict)
                .map_err(pdf_err)?;
            let key = format!("PS{i}");
            let get = |kind: &[u8], key: &str| {
                res.get(kind)
                    .and_then(Object::as_dict)
                    .and_then(|d| d.get(key.as_bytes()))
                    .map_err(pdf_err)
            };
            let group = get(b"Properties", &key)?;
            let ocg = group
                .as_reference()
                .and_then(|id| doc.get_dictionary(id))
                .map_err(pdf_err)?;
            let colors = get(b"ColorSpace", &key)?.as_array().map_err(pdf_err)?;
            let state = get(b"ExtGState", "PSOver")?.as_dict().map_err(pdf_err)?;
            if !groups.contains(group)
                || ocg.get(b"Name").ok() != Some(&text_string(&step.name))
                || ocg.get(b"GTS_Metadata").ok() != Some(&Object::Dictionary(step.metadata()))
                || !matches!(&colors[..], [Object::Name(s),Object::Name(n),_,_] if s==b"Separation" && n==step.ink.name.as_bytes())
                || ![b"op", b"OP"]
                    .iter()
                    .all(|key| state.get(*key).ok() == Some(&Object::Boolean(true)))
            {
                return Err(format!(
                    "processing step {} differs from its binding",
                    step.name
                ));
            }
        }
    }
    Ok(())
}
