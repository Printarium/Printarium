//! usvg deliberately ignores unsupported or malformed input. Validate a
//! closed subset first, then send only its normalized XML to the renderer.
use crate::graphics::mm;
use crate::ir::Point;
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use svgtypes::{Length, LengthUnit as Unit, NumberListParser, Paint, PathParser};

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const MAX_WORK: usize = 250_000;

pub(super) fn normalize(bytes: &[u8], size: Option<Point>) -> Result<(Point, String), String> {
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("SVG input exceeds 16 MiB".into());
    }
    let source = std::str::from_utf8(bytes).map_err(|_| "SVG input must be UTF-8")?;
    let doc = Document::parse_with_options(
        source,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 100_000,
            ..Default::default()
        },
    )
    .map_err(|e| format!("invalid SVG XML: {e}"))?;
    if doc.descendants().any(|n| n.is_pi()) {
        return Err("SVG contains an XML processing instruction".into());
    }
    let root = doc.root_element();
    if root.tag_name().name() != "svg"
        || !matches!(root.tag_name().namespace(), None | Some(SVG_NS))
    {
        return Err("invalid SVG root element or namespace".into());
    }
    let size = match size {
        Some((w, h)) if w > 0 && h > 0 => (w, h),
        Some(_) => return Err("SVG width and height must be positive".into()),
        None => (
            physical(root.attribute("width"))?,
            physical(root.attribute("height"))?,
        ),
    };
    let mut check = Check::default();
    check.write(root, 0, false, size)?;
    for id in check.references {
        check.work += check
            .clips
            .get(&id)
            .ok_or_else(|| format!("missing SVG clip path #{id}"))?;
        if check.work > MAX_WORK {
            return Err("SVG clipping exceeds the path budget".into());
        }
    }
    Ok((size, check.xml))
}

fn physical(value: Option<&str>) -> Result<i64, String> {
    let missing = "set width and height in physical units on the SVG root or pass an explicit size";
    let length = value
        .ok_or(missing)?
        .trim()
        .parse::<Length>()
        .map_err(|_| missing)?;
    let scale = match length.unit {
        Unit::Mm => 1_000_000.,
        Unit::Cm => 10_000_000.,
        Unit::In => 25_400_000.,
        Unit::Pt => 25_400_000. / 72.,
        Unit::Pc => 25_400_000. / 6.,
        _ => return Err(missing.into()),
    };
    let nm = (length.number * scale).round_ties_even();
    if !(1.0..i64::MAX as f64).contains(&nm) {
        return Err("invalid physical SVG dimensions".into());
    }
    Ok(nm as i64)
}

#[derive(Default)]
struct Check {
    xml: String,
    ids: HashSet<String>,
    clips: HashMap<String, usize>,
    references: Vec<String>,
    work: usize,
}

fn shape(tag: &str) -> bool {
    matches!(
        tag,
        "path" | "rect" | "circle" | "ellipse" | "line" | "polygon" | "polyline"
    )
}

impl Check {
    fn write(
        &mut self,
        node: Node<'_, '_>,
        depth: usize,
        in_clip: bool,
        size: Point,
    ) -> Result<(), String> {
        if depth > 48 {
            return Err("SVG nesting is too deep".into());
        }
        let tag = node.tag_name().name();
        let parent = node.parent_element().map(|p| p.tag_name().name());
        if node.tag_name().namespace() != node.document().root_element().tag_name().namespace() {
            return Err("SVG contains a foreign namespace".into());
        }
        if matches!(tag, "title" | "desc")
            && node.attributes().len() == 0
            && !node.children().any(|n| n.is_element())
        {
            return Ok(());
        }
        let allowed = match parent {
            None => tag == "svg",
            Some("svg" | "g") => shape(tag) || matches!(tag, "g" | "defs" | "clipPath"),
            Some("defs") => tag == "clipPath",
            Some("clipPath") => shape(tag),
            _ => false,
        };
        if !allowed {
            if matches!(tag, "text" | "tspan" | "textPath") {
                return Err("convert SVG text to paths before importing".into());
            }
            return Err(format!("unsupported SVG element <{tag}>"));
        }
        let start = self.work;
        self.work += 1;
        let in_clip = in_clip || tag == "clipPath";
        let mut attrs = BTreeMap::new();
        for attr in node.attributes() {
            if attr.namespace().is_some() {
                return Err(format!(
                    "unsupported namespaced SVG attribute {}",
                    attr.name()
                ));
            }
            if attr.name() != "style" {
                attrs.insert(attr.name(), attr.value().trim());
            }
        }
        // Inline presentation properties have precedence over XML attributes.
        // Reject all other CSS, including escapes, external links and selectors.
        if let Some(style) = node.attribute("style") {
            for property in style.split(';').map(str::trim).filter(|v| !v.is_empty()) {
                let (key, value) = property.split_once(':').ok_or("invalid inline SVG style")?;
                if !presentation(key.trim()) {
                    return Err(format!("unsupported SVG style property {key}"));
                }
                attrs.insert(key.trim(), value.trim());
            }
        }
        let required: &[&str] = match tag {
            "clipPath" => &["id"],
            "path" => &["d"],
            "rect" => &["width", "height"],
            "circle" => &["r"],
            "ellipse" => &["rx", "ry"],
            "polygon" | "polyline" => &["points"],
            _ => &[],
        };
        for name in required {
            if !attrs.contains_key(name) {
                return Err(format!("SVG <{tag}> is missing the {name} attribute"));
            }
        }
        write!(self.xml, "<{tag}").unwrap();
        if tag == "svg" {
            // Override the viewport before viewBox fitting, not after. SVG user
            // units without a viewBox are CSS pixels (96 per inch).
            let (w, h) = mm(size);
            let (w, h) = (w * 96. / 25.4, h * 96. / 25.4);
            write!(self.xml, r#" xmlns="{SVG_NS}" width="{w}" height="{h}""#).unwrap();
        }
        for (&key, &value) in &attrs {
            if tag == "svg" && matches!(key, "width" | "height") {
                continue;
            }
            if value.is_empty()
                || value.contains(['"', '<', '>', '&'])
                || !self.attribute(tag, key, value, in_clip)
            {
                return Err(format!(
                    "invalid or unsupported attribute {key} on SVG <{tag}>"
                ));
            }
            write!(self.xml, r#" {key}="{value}""#).unwrap();
        }
        if self.work > MAX_WORK {
            return Err("SVG exceeds the path budget".into());
        }
        self.xml.push('>');
        for child in node.children() {
            if child.is_element() {
                self.write(child, depth + 1, in_clip, size)?;
            } else if child.is_text() && !child.text().unwrap_or_default().trim().is_empty() {
                return Err("convert SVG text to paths before importing".into());
            }
        }
        if tag == "clipPath" {
            if self.work == start + 1 {
                return Err("empty SVG clip path".into());
            }
            self.clips.insert(attrs["id"].to_owned(), self.work - start);
        }
        write!(self.xml, "</{tag}>").unwrap();
        Ok(())
    }

    fn attribute(&mut self, tag: &str, key: &str, value: &str, in_clip: bool) -> bool {
        let length = || value.parse::<Length>().ok().filter(|n| valid_length(*n));
        match key {
            "id" => {
                value
                    .chars()
                    .all(|c| c.is_alphanumeric() || "-_.".contains(c))
                    && self.ids.insert(value.to_owned())
            }
            "version" if tag == "svg" => matches!(value, "1.0" | "1.1" | "2.0"),
            "viewBox" if tag == "svg" => {
                value.parse::<svgtypes::ViewBox>().is_ok_and(|v| {
                    usvg::NonZeroRect::from_xywh(v.x as f32, v.y as f32, v.w as f32, v.h as f32)
                        .is_some()
                }) && numbers(value) == Some(4)
            }
            "preserveAspectRatio" if tag == "svg" => {
                value.parse::<svgtypes::AspectRatio>().is_ok() && {
                    let mut words = value.split_ascii_whitespace();
                    let _ = words.next();
                    matches!(words.next(), None | Some("meet" | "slice")) && words.next().is_none()
                }
            }
            "overflow" if tag == "svg" => value == "hidden",
            "clipPathUnits" if tag == "clipPath" => {
                matches!(value, "objectBoundingBox" | "userSpaceOnUse")
            }
            "transform" if tag != "defs" => value.parse::<svgtypes::Transform>().is_ok_and(|t| {
                let m = usvg::Transform::from_row(
                    t.a as f32, t.b as f32, t.c as f32, t.d as f32, t.e as f32, t.f as f32,
                );
                m.is_valid() && m.invert().is_some()
            }),
            "d" if tag == "path" => path_cost(value).is_some_and(|cost| {
                self.work += cost;
                cost >= 2
            }),
            "points" if matches!(tag, "polyline" | "polygon") => numbers(value).is_some_and(|n| {
                self.work += n / 2;
                n >= 4 && n % 2 == 0
            }),
            "x" | "y" if tag == "rect" => length().is_some(),
            "width" | "height" if tag == "rect" => length().is_some_and(|n| n.number > 0.),
            "rx" | "ry" if matches!(tag, "rect" | "ellipse") => {
                length().is_some_and(|n| n.number > 0. || tag == "rect" && n.number == 0.)
            }
            "r" if tag == "circle" => length().is_some_and(|n| n.number > 0.),
            "cx" | "cy" if matches!(tag, "circle" | "ellipse") => length().is_some(),
            "x1" | "x2" | "y1" | "y2" if tag == "line" => length().is_some(),
            "clip-path" if !in_clip && tag != "defs" => {
                if value == "none" {
                    return true;
                }
                if let Some(id) = value
                    .strip_prefix("url(#")
                    .and_then(|s| s.strip_suffix(')'))
                {
                    self.references.push(id.to_owned());
                    true
                } else {
                    false
                }
            }
            "fill" | "stroke" => matches!(
                Paint::from_str(value),
                Ok(Paint::None | Paint::Color(_) | Paint::CurrentColor | Paint::Inherit)
            ),
            "color" => value.parse::<svgtypes::Color>().is_ok(),
            "fill-rule" | "clip-rule" => matches!(value, "nonzero" | "evenodd"),
            "opacity" | "stroke-opacity" | "fill-opacity" => {
                number(value).is_some_and(|v| (0.0..=1.0).contains(&v))
            }
            "stroke-width" => length().is_some_and(|n| n.number >= 0.),
            "stroke-linecap" => matches!(value, "butt" | "round" | "square"),
            "stroke-linejoin" => matches!(value, "miter" | "round" | "bevel"),
            "stroke-miterlimit" => number(value).is_some_and(|v| v >= 1.),
            "stroke-dasharray" => {
                value == "none"
                    || svgtypes::LengthListParser::from(value)
                        .enumerate()
                        .all(|(i, v)| i < 256 && v.is_ok_and(|n| valid_length(n) && n.number >= 0.))
            }
            "stroke-dashoffset" => length().is_some(),
            _ => false,
        }
    }
}

fn presentation(key: &str) -> bool {
    matches!(
        key,
        "clip-path"
            | "fill"
            | "stroke"
            | "color"
            | "fill-rule"
            | "clip-rule"
            | "opacity"
            | "stroke-opacity"
            | "fill-opacity"
            | "stroke-width"
            | "stroke-linecap"
            | "stroke-linejoin"
            | "stroke-miterlimit"
            | "stroke-dasharray"
            | "stroke-dashoffset"
    )
}

fn valid_length(n: Length) -> bool {
    !matches!(n.unit, Unit::Em | Unit::Ex) && n.number.abs() <= 1e9
}

// Inspect raw commands before allowing arc subdivision. A tiny ellipse axis
// paired with a huge one can expand a single command to an unbounded curve list.
fn path_cost(value: &str) -> Option<usize> {
    use svgtypes::PathSegment::*;
    let mut count = 0;
    let mut arcs = false;
    let bounded = |n: f64| n.abs() <= 1e9;
    for segment in PathParser::from(value) {
        count += 1;
        let valid = match segment.ok()? {
            MoveTo { x, y, .. } | LineTo { x, y, .. } | SmoothQuadratic { x, y, .. } => {
                [x, y].into_iter().all(bounded)
            }
            HorizontalLineTo { x, .. } => bounded(x),
            VerticalLineTo { y, .. } => bounded(y),
            CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
                ..
            } => [x1, y1, x2, y2, x, y].into_iter().all(bounded),
            SmoothCurveTo { x2, y2, x, y, .. } => [x2, y2, x, y].into_iter().all(bounded),
            Quadratic { x1, y1, x, y, .. } => [x1, y1, x, y].into_iter().all(bounded),
            EllipticalArc {
                rx,
                ry,
                x_axis_rotation,
                x,
                y,
                ..
            } => {
                arcs = true;
                let (a, b) = (rx.abs(), ry.abs());
                [x, y, a, b, x_axis_rotation].into_iter().all(bounded)
                    && (a.min(b) == 0. || a.max(b) <= 1e6 * a.min(b))
            }
            ClosePath { .. } => true,
        };
        if !valid || count > MAX_WORK {
            return None;
        }
    }
    if arcs {
        count = 0;
        for piece in svgtypes::SimplifyingPathParser::from(value) {
            piece.ok()?;
            count += 1;
            if count > MAX_WORK {
                return None;
            }
        }
    }
    Some(count)
}

fn number(value: &str) -> Option<f64> {
    let n = value.parse::<svgtypes::Number>().ok()?.0;
    (n as f32).is_finite().then_some(n)
}

fn numbers(value: &str) -> Option<usize> {
    let mut count = 0;
    for n in NumberListParser::from(value) {
        if !(n.ok()? as f32).is_finite() {
            return None;
        }
        count += 1;
    }
    Some(count)
}
