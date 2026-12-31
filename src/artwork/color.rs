//! Native colour operands. A process subset with overprint uses DeviceN so
//! omitted plates and explicitly written zeroes remain distinguishable.
use crate::ir::{Appearance, Color, Ink};
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use std::fmt::Write;

use crate::ir::PROCESS;
fn array<const N: usize>(a: [f64; N]) -> Object {
    Object::Array(a.map(Object::from).to_vec())
}
fn lab() -> Object {
    Object::Array(vec![
        "Lab".into(),
        dictionary! {
            "WhitePoint"=>array([0.9642,1.,0.8249]),"Range"=>array([-128.,127.,-128.,127.])
        }
        .into(),
    ])
}

fn components(c: &Appearance) -> Result<[f64; 3], String> {
    match c {
        Appearance::Rgb(rgb) => Ok(rgb.map(|v| f64::from(v) / 255.)),
        Appearance::Lab([l, a, b])
            if (-128. ..=127.).contains(a) && (-128. ..=127.).contains(b) =>
        {
            Ok([*l, *a, *b])
        }
        _ => Err("Lab components exceed the range supported by the PDF backend".into()),
    }
}

pub(crate) fn separation(ink: &Ink, rgb: &Object) -> Result<Object, String> {
    let alternate = ink
        .alternate
        .as_ref()
        .ok_or("spot ink needs an alternate color")?;
    let (space, white) = match alternate {
        Appearance::Rgb(_) => (rgb.clone(), [1.; 3]),
        Appearance::Lab(_) => (lab(), [100., 0., 0.]),
    };
    let tint = dictionary! {"FunctionType"=>2,"N"=>1,"Domain"=>array([0.,1.]),"C0"=>array(white),"C1"=>array(components(alternate)?)};
    Ok(Object::Array(vec![
        "Separation".into(),
        Object::Name(ink.name.as_bytes().to_vec()),
        space,
        tint.into(),
    ]))
}

fn process_subset(doc: &mut Document, parts: &[(Ink, f64)]) -> Object {
    // Exact multilinear interpolation on all 2^N corners. N <= 4.
    let mut samples = Vec::new();
    for bits in 0..1usize << parts.len() {
        for plate in PROCESS {
            let on = parts
                .iter()
                .position(|(ink, _)| ink.name == plate)
                .is_some_and(|n| bits & (1 << n) != 0);
            samples.push(if on { 255 } else { 0 });
        }
    }
    let domain = Object::Array(
        (0..parts.len())
            .flat_map(|_| [0.into(), 1.into()])
            .collect(),
    );
    let func=doc.add_object(Stream::new(dictionary!{
        "FunctionType"=>0,"BitsPerSample"=>8,"Domain"=>domain,"Size"=>vec![2.into();parts.len()],
        "Range"=>array([0.,1.,0.,1.,0.,1.,0.,1.])
    },samples));
    let names = parts
        .iter()
        .map(|(ink, _)| Object::Name(ink.name.as_bytes().to_vec()))
        .collect();
    Object::Array(vec![
        "DeviceN".into(),
        Object::Array(names),
        "DeviceCMYK".into(),
        func.into(),
    ])
}

pub fn paint(
    doc: &mut Document,
    spaces: &mut Dictionary,
    rgb: &Object,
    color: &Color,
    stroke: bool,
    overprint: bool,
) -> Result<String, String> {
    let mut out = String::new();
    if overprint {
        out.push_str("/Over gs\n");
    }
    let (cs, sc, k) = if stroke {
        ("CS", "SCN", "K")
    } else {
        ("cs", "scn", "k")
    };
    let name = format!("C{}", spaces.len());
    match color {
        Color::Appearance(appearance) => {
            let (key, space) = match appearance {
                Appearance::Lab(_) => ("Lab50", lab()),
                Appearance::Rgb(_) => ("sRGB", rgb.clone()),
            };
            spaces.set(key, space);
            let [r, g, b] = components(appearance)?;
            writeln!(out, "/{key} {cs} {r:.10} {g:.10} {b:.10} {sc}").unwrap();
        }
        Color::Tints(parts) if parts.iter().all(|(ink, _)| ink.alternate.is_none()) => {
            if overprint && parts.len() < 4 {
                if parts.is_empty() {
                    return Ok(String::new());
                }
                spaces.set(name.as_str(), process_subset(doc, parts));
                write!(out, "/{name} {cs} ").unwrap();
                for (_, value) in parts {
                    write!(out, "{value:.10} ").unwrap();
                }
                writeln!(out, "{sc}").unwrap();
            } else {
                for plate in PROCESS {
                    let value = parts
                        .iter()
                        .find(|(ink, _)| ink.name == plate)
                        .map_or(0., |p| p.1);
                    write!(out, "{value:.10} ").unwrap();
                }
                writeln!(out, "{k}").unwrap();
            }
        }
        Color::Tints(parts) if parts.len() == 1 => {
            let (ink, level) = &parts[0];
            spaces.set(name.as_str(), separation(ink, rgb)?);
            writeln!(out, "/{name} {cs} {level:.10} {sc}").unwrap();
        }
        _ => return Err("no verified tint transform for this combination of inks".into()),
    }
    Ok(out)
}
