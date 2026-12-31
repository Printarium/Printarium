use super::{Env, Value, charge, number, production::*, shapes::shape};
use crate::ir::*;
use num_bigint::BigInt;
use num_traits::ToPrimitive;
use std::{collections::HashSet, path::Path as FilePath, sync::Arc};

type Result<T> = std::result::Result<T, String>;
macro_rules! get {
    ($method:ident, $variant:ident, $ty:ty) => {
        pub(super) fn $method(&self) -> Result<$ty> {
            match self {
                Value::$variant(x) => Ok(x.clone()),
                _ => Err(concat!("expected ", stringify!($variant)).into()),
            }
        }
    };
}
impl Value {
    pub(super) fn index(&self) -> Result<usize> {
        match self {
            Value::Int(n) => n
                .to_usize()
                .ok_or_else(|| "integer must be a nonnegative index".into()),
            _ => Err("expected an integer".into()),
        }
    }
    get!(length, Length, i64);
    get!(real, Real, f64);
    get!(angle, Angle, i64);
    get!(flag, Bool, bool);
    get!(text, Text, Arc<str>);
    get!(path, Path, Arc<Path>);
    get!(segment, Segment, Segment);
    get!(layer, Layer, Arc<Layer>);
    get!(joint, Joint, Arc<Link>);
    get!(blank, Blank, Arc<Blank>);
    get!(check, Check, Arc<Requirement>);
    get!(part, Part, Arc<Draft>);
    get!(step, Step, Arc<Step>);
    get!(mask, Coverage, Arc<Mask>);
    get!(side, Side, Side);
    get!(ink, Ink, Arc<Ink>);
    get!(color, Color, Arc<Color>);

    pub(super) fn point(&self) -> Result<Point> {
        let p = self.list()?;
        Ok((p[0].length()?, p[1].length()?))
    }
    pub(super) fn paths(&self) -> Result<Region> {
        let paths = self
            .list()?
            .iter()
            .map(Value::path)
            .collect::<Result<Region>>()?;
        if paths.is_empty() {
            return Err("expected at least one path".into());
        }
        Ok(paths)
    }
    pub(super) fn region(&self) -> Result<Region> {
        let paths = self.paths()?;
        if paths.iter().any(|p| !p.closed) {
            return Err("a region requires an outer ring and all rings must be closed".into());
        }
        Ok(paths)
    }
    pub(super) fn layers(&self) -> Result<Vec<Arc<Layer>>> {
        self.list()?.iter().map(Value::layer).collect()
    }
    pub(super) fn unit(&self) -> Result<f64> {
        let v = self.real()?;
        if !(0.0..=1.0).contains(&v) {
            return Err("tint and opacity must be in [0, 1]".into());
        }
        Ok(v)
    }
    fn axis(&self) -> Result<Axis> {
        let p = self.list()?;
        Ok([p[0].real()?, p[1].real()?, p[2].real()?])
    }
    pub(super) fn pose(&self) -> Result<Pose> {
        let v = self.list()?;
        let o = v[0].list()?;
        let pose = Pose {
            origin: [o[0].length()?, o[1].length()?, o[2].length()?],
            x: v[1].axis()?,
            y: v[2].axis()?,
        };
        pose.validate_axes()?;
        Ok(pose)
    }
}
pub(super) fn name(v: &Value) -> Result<String> {
    let n = v.text()?;
    if n.is_empty() || n.trim() != &*n || n.chars().any(char::is_control) {
        return Err("empty name or invalid characters in name".into());
    }
    Ok(n.to_string())
}
pub(super) fn items(value: Option<&Value>) -> Result<&[Value]> {
    value.map_or(Ok(&[]), Value::list)
}
pub(super) fn length_or_zero(value: Option<&Value>) -> Result<i64> {
    value.map_or(Ok(0), Value::length)
}
fn joint(a: &Env) -> Result<Value> {
    let mark = match a.get("mark") {
        Some(v) if !v.text()?.is_empty() => name(v)?,
        _ => String::new(),
    };
    if matches!(mark.as_str(), "cut" | "slit") {
        return Err("cut and slit are reserved marks and cannot label a joint".into());
    }
    let j = Joint {
        a: a["a"].index()?,
        b: a["b"].index()?,
        angle: a["angle"].angle()?,
        mark,
    };
    if j.a == j.b {
        return Err("a joint must connect two distinct faces".into());
    }
    let width = a.get("width").map(Value::length).transpose()?;
    if width.is_some_and(|w| w <= 0) {
        return Err("explicit bend width must be positive".into());
    }
    Ok(Value::Joint(Arc::new(Link { joint: j, width })))
}

// An array may repeat the same Arc many times. Reserve the new vectors and
// strings before copying them, never the shared Path or Layer contents.
pub(super) fn charge_blank(bytes: &mut usize, blank: &Blank) -> Result<()> {
    for face in &blank.faces {
        charge(bytes, size_of::<Region>() + size_of_val(face.as_slice()))?;
    }
    for joint in &blank.joints {
        charge(
            bytes,
            size_of::<Joint>() + size_of::<i64>() + joint.mark.len(),
        )?;
    }
    charge(
        bytes,
        blank.material.angles.len() * size_of::<(usize, i64)>(),
    )?;
    Ok(())
}

pub(super) fn form(f: &str, a: &Env, bytes: &mut usize) -> Result<Value> {
    use crate::form;
    let blank = match f {
        "fold" | "develop" => {
            let faces = a["faces"].list()?;
            let links = items(a.get("joints"))?;
            for face in faces {
                charge(
                    bytes,
                    size_of::<Region>()
                        + size_of::<Point>()
                        + face.list()?.len() * size_of::<Arc<Path>>(),
                )?;
            }
            for link in links {
                charge(bytes, size_of::<Link>() + link.joint()?.joint.mark.len())?;
            }
            let faces = faces.iter().map(Value::region).collect::<Result<_>>()?;
            let links = links
                .iter()
                .map(|v| Ok((*v.joint()?).clone()))
                .collect::<Result<_>>()?;
            let thickness = length_or_zero(a.get("thickness"))?;
            let radius = length_or_zero(a.get("radius"))?;
            if f == "fold" {
                form::fold(faces, links, thickness, radius)?
            } else {
                let corners = a.get("corners").map(Value::text).transpose()?;
                form::develop(
                    faces,
                    links,
                    thickness,
                    radius,
                    corners.as_deref().unwrap_or("strict"),
                )?
            }
        }
        "cylinder" => return joint(a),
        "pose" => {
            let mut angles = Vec::new();
            for entry in a["angles"].list()? {
                let triple = entry.list()?;
                angles.push((triple[0].index()?, triple[1].index()?, triple[2].angle()?));
            }
            let b = a["blank"].blank()?;
            charge_blank(bytes, &b)?;
            charge(bytes, size_of_val(b.offsets.as_slice()))?;
            form::pose(&b, &angles)?
        }
        "point" => {
            let (x, y) = a["blank"]
                .blank()?
                .point(a["face"].index()?, a["p"].point()?)?;
            return Ok(Value::List(vec![Value::Length(x), Value::Length(y)].into()));
        }
        "place" => {
            let (x, y) = a["blank"].blank()?.point(a["face"].index()?, (0, 0))?;
            let layer = a["layer"].layer()?;
            return Ok(Value::Layer(if (x, y) == (0, 0) {
                layer
            } else {
                Arc::new(Layer::Transform((1., 0., 0., 1., x, y), layer))
            }));
        }
        _ => return Err("unknown material function".into()),
    };
    Ok(Value::Blank(Arc::new(blank)))
}

pub(crate) fn rgb_bytes(hex: &str) -> Result<[u8; 3]> {
    if hex.len() != 7 || !hex.starts_with('#') || !hex[1..].bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("expected an RGB color in #RRGGBB format".into());
    }
    let v = u32::from_str_radix(&hex[1..], 16).map_err(|_| "invalid RGB color")?;
    Ok([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

fn color(f: &str, a: &Env) -> Result<Value> {
    let c = match f {
        "rgb" => Color::Appearance(Appearance::Rgb(rgb_bytes(&a["hex"].text()?)?)),
        "black" => Color::black(),
        "lab" => {
            let l = a["l"].real()?;
            if !(0.0..=100.0).contains(&l) {
                return Err("Lab lightness must be in [0, 100]".into());
            }
            Color::Appearance(Appearance::Lab([l, a["a"].real()?, a["b"].real()?]))
        }
        "ink" => {
            let name = name(&a["name"])?;
            if matches!(name.as_str(), "None" | "All") {
                return Err("reserved ink name".into());
            }
            let process = PROCESS.contains(&name.as_str());
            let alternate = match a.get("alternate") {
                Some(v) if !process => match &*v.color()? {
                    Color::Appearance(c) => Some(c.clone()),
                    _ => return Err("alternate color must be an appearance color".into()),
                },
                None if process => None,
                _ => return Err("supply an alternate color for spot inks only".into()),
            };
            return Ok(Value::Ink(Arc::new(Ink { name, alternate })));
        }
        "tint" => {
            let mut names = HashSet::new();
            let mut items = Vec::new();
            for v in a["parts"].list()? {
                let pair = v.list()?;
                let ink = pair[0].ink()?;
                if !names.insert(ink.name.clone()) {
                    return Err("duplicate ink".into());
                }
                items.push(((*ink).clone(), pair[1].unit()?));
            }
            Color::Tints(items)
        }
        _ => return Err("unknown color function".into()),
    };
    Ok(Value::Color(Arc::new(c)))
}

fn draw(f: &str, a: &Env) -> Result<Value> {
    let layer = match f {
        "line" => return Ok(Value::Segment(Segment::Line(a["to"].point()?))),
        "cubic" => {
            return Ok(Value::Segment(Segment::Cubic(
                a["c1"].point()?,
                a["c2"].point()?,
                a["to"].point()?,
            )));
        }
        "arc" => {
            return Ok(Value::Segment(Segment::Arc {
                center: a["center"].point()?,
                to: a["to"].point()?,
                ccw: a.get("ccw").map_or(Ok(true), Value::flag)?,
            }));
        }
        "path" => {
            let start = a["start"].point()?;
            let closed = a.get("closed").map_or(Ok(false), Value::flag)?;
            let mut segments = Vec::new();
            let mut p = start;
            for v in a["segments"].list()? {
                let s = v.segment()?;
                if let Segment::Arc { center, to, .. } = s {
                    let dist = |q: Point| {
                        let x = BigInt::from(q.0) - center.0;
                        let y = BigInt::from(q.1) - center.1;
                        &x * &x + &y * &y
                    };
                    if center == p || dist(p) != dist(to) {
                        return Err("both arc endpoints must have the same positive radius".into());
                    }
                }
                p = s.end();
                segments.push(s);
            }
            if segments.is_empty() {
                return Err("a path requires at least one segment".into());
            }
            if closed && p != start {
                segments.push(Segment::Line(start))
            }
            return Ok(Value::Path(Arc::new(Path {
                start,
                segments,
                closed,
            })));
        }
        "fill" | "stroke" => {
            let color = (*a["color"].color()?).clone();
            let overprint = a.get("overprint").map_or(Ok(false), Value::flag)?;
            if overprint && matches!(color, Color::Appearance(_)) {
                return Err("overprint requires explicit ink tints".into());
            }
            if f == "fill" {
                Layer::Fill {
                    region: a["region"].region()?,
                    color,
                    overprint,
                }
            } else {
                let width = a["width"].length()?;
                if width <= 0 {
                    return Err("stroke width must be positive".into());
                }
                Layer::Stroke {
                    path: a["path"].path()?,
                    color,
                    width,
                    overprint,
                }
            }
        }
        "knockout" => Layer::Fill {
            region: a["area"].region()?,
            color: Color::Tints(vec![]),
            overprint: false,
        },
        "clip" => Layer::Clip(a["region"].region()?, a["layer"].layer()?),
        "bleed" => Layer::Bleed {
            layer: a["layer"].layer()?,
            edges: a.get("edges").map(Value::paths).transpose()?,
            id: a.get("id").map(name).transpose()?,
        },
        "group" => Layer::Group {
            layers: a["layers"].layers()?,
            opacity: a.get("opacity").map_or(Ok(1.), Value::unit)?,
        },
        "transform" => {
            let m = a["matrix"].list()?;
            let v = (
                m[0].real()?,
                m[1].real()?,
                m[2].real()?,
                m[3].real()?,
                m[4].length()?,
                m[5].length()?,
            );
            let det = v.0 * v.3 - v.1 * v.2;
            if !det.is_finite() || det == 0. {
                return Err("matrix is singular or out of range".into());
            }
            Layer::Transform(v, a["layer"].layer()?)
        }
        _ => return Err("unknown drawing function".into()),
    };
    Ok(Value::Layer(Arc::new(layer)))
}

pub(super) fn call(
    module: &str,
    f: &str,
    path: &FilePath,
    site: Site,
    args: Env,
    bytes: &mut usize,
    resources: &mut crate::graphics::Resources,
) -> Result<Value> {
    match module {
        "" => intrinsic(f, args, bytes, site),
        "math" => number::math(f, args.values().next().ok_or("missing argument")?),
        "paper" if f == "join" => joint(&args),
        "paper" if f == "add" => part(f, &args, bytes, site),
        "paper" => shape(f, &args, bytes),
        "side" => Ok(Value::Side(if f == "reverse" {
            Side::Reverse
        } else {
            Side::Front
        })),
        "rule" | "fit" => requirement(f, &args, site),
        "tool" | "finish" | "code" | "step" => operation(f, &args, site, bytes),
        "form" => form(f, &args, bytes),
        "draw" => draw(f, &args),
        "color" => color(f, &args),
        "art" => super::graphic::art(f, path, &args, resources, bytes),
        _ => Err("unknown standard function".into()),
    }
}

fn intrinsic(f: &str, mut args: Env, bytes: &mut usize, site: Site) -> Result<Value> {
    match f {
        "repeat" => {
            let count = args["count"].index()?;
            let value = &args["value"];
            let bytes_per = size_of::<Value>()
                + if let Value::Int(n) = value {
                    n.bits() as usize / 8
                } else {
                    0
                };
            if count > *bytes / bytes_per {
                return Err(super::MEMORY_LIMIT.into());
            }
            Ok(Value::List(vec![value.clone(); count].into()))
        }
        "reverse" => Ok(Value::List(
            args["xs"].list()?.iter().rev().cloned().collect(),
        )),
        "len" => Ok(Value::Int(args["xs"].array_len()?.into())),
        "text" => match args.remove("x").unwrap() {
            Value::Text(v) => Ok(Value::Text(v)),
            Value::Bool(v) => Ok(Value::Text(v.to_string().into())),
            Value::Int(v) => Ok(Value::Text(v.to_string().into())),
            Value::Real(v) => Ok(Value::Text(number::decimal(v).into())),
            _ => Err("text expects text, a number or a boolean".into()),
        },
        "point" | "size" => {
            let keys = if f == "point" { ["x", "y"] } else { ["w", "h"] };
            Ok(Value::List(keys.map(|k| args.remove(k).unwrap()).into()))
        }
        "inMM" => number::binary(
            args.remove("length").unwrap(),
            "/",
            Value::Length(1_000_000),
        ),
        "min" | "max" => {
            let a = args.remove("a").unwrap();
            let b = args.remove("b").unwrap();
            let op = if f == "min" { "<=" } else { ">=" };
            Ok(if number::binary(a.clone(), op, b.clone())?.flag()? {
                a
            } else {
                b
            })
        }
        "all" => Ok(Value::Bool(
            args["xs"]
                .list()?
                .iter()
                .all(|v| matches!(v, Value::Bool(true))),
        )),
        "range" => {
            let n = args["n"].index()?;
            if n > *bytes / size_of::<Value>() {
                return Err(super::MEMORY_LIMIT.into());
            }
            Ok(Value::List((0..n).map(|i| Value::Int(i.into())).collect()))
        }
        "append" => {
            let value = args.remove("value").unwrap();
            args["xs"].append(value, bytes)
        }
        "concat" => {
            let mut out = Vec::new();
            for row in args["xs"].list()? {
                let items = row.list()?;
                if items.len() + out.len() > *bytes / size_of::<Value>() {
                    return Err(super::MEMORY_LIMIT.into());
                }
                out.extend_from_slice(items);
            }
            Ok(Value::List(out.into()))
        }
        "part" | "instance" => part(f, &args, bytes, site),
        _ => super::prelude::call(f, site, args, bytes),
    }
}
