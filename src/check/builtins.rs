//! One ordered signature table for checking, argument binding and editor hints.
use super::{Signature, Ty};

#[derive(Debug)]
pub(crate) struct Builtin {
    pub(crate) module: &'static str,
    pub(crate) name: &'static str,
    params: &'static [(&'static str, &'static str, DefaultValue)],
    pub(crate) result: &'static str,
}

#[derive(Debug, Clone, Copy)]
enum DefaultValue {
    Required,
    Omitted,
    Literal(&'static str),
}

macro_rules! sig {
    (@default) => { DefaultValue::Required };
    (@default ?) => { DefaultValue::Omitted };
    (@default $value:literal) => { DefaultValue::Literal($value) };
    (@result $name:ident) => { stringify!($name) };
    (@result $name:literal) => { $name };
    ($module:literal, $name:ident ($($param:ident : $ty:literal $(= $default:tt)?),*) -> $result:tt) => {
        Builtin {
            module: $module,
            name: stringify!($name),
            params: &[$((stringify!($param), $ty, sig!(@default $($default)?))),*],
            result: sig!(@result $result),
        }
    }
}

#[rustfmt::skip]
pub(crate) static BUILTINS: &[Builtin] = &[
    sig!("", len(xs: "") -> Int),
    sig!("", reverse(xs: "[T]") -> "[T]"),
    sig!("", repeat(value: "T", count: "Int") -> "[T]"),
    sig!("", text(x: "") -> Text),
    sig!("", range(n: "Int") -> "[Int]"),
    sig!("", append(xs: "[T]", value: "T") -> "[T]"),
    sig!("", concat(xs: "[[T]]") -> "[T]"),
    sig!("", all(xs: "[Bool]") -> Bool),
    sig!("", max(a: "T", b: "T") -> "T"),
    sig!("", min(a: "T", b: "T") -> "T"),
    sig!("", inMM(length: "Length") -> Real),
    sig!("", point(x: "Length", y: "Length") -> Point),
    sig!("", size(w: "Length", h: "Length") -> Size),
    sig!("", panel(key: "Text", x: "Length", y: "Length", w: "Length", h: "Length") -> Panel),
    sig!("", hinge(a: "Text", b: "Text", angle: "Angle", mark: "Text" = "\"\"") -> Seam),
    sig!("", develop(panels: "[Panel]", seams: "[Seam]", thickness: "Length", radius: "Length", corners: "Text" = "\"relief\"") -> Blank),
    sig!("", face(blank: "Blank", key: "Text") -> Face),
    sig!("", locate(face: "Face", p: "Point") -> Point),
    sig!("", on(face: "Face", layer: "Layer") -> Layer),
    sig!("", clearance(inner: "Face", outer: "Face", clearance: "Length") -> Check),
    sig!("", bond(inner: "Face", outer: "Face", area: "Region", separation: "Length" = "0mm") -> Check),
    sig!("", contact(local: "Face", other: "Part", face: "Text", separation: "Length" = "0mm") -> Check),
    sig!("", tile(size: "Size", front: "[Layer]" = "[]", reverse: "[Layer]" = "[]", marks: "[Step]" = "[]") -> Tile),
    sig!("", place(key: "Text", tile: "Tile", at: "Point") -> Placement),
    sig!("", part(blank: "Blank", front: "[Layer]" = "[]", reverse: "[Layer]" = "[]", marks: "[Step]" = "[]", placed: "[Placement]" = "[]", checks: "[Check]" = "[]") -> Part),
    sig!("", instance(key: "Text", part: "Part", pose: "Pose" = ?) -> Part),
    sig!("paper", join(a: "Int", b: "Int", angle: "Angle", mark: "Text" = "\"\"") -> Joint),
    sig!("paper", add(part: "Part", front: "[Layer]" = "[]", reverse: "[Layer]" = "[]",
        marks: "[Step]" = "[]", checks: "[Check]" = "[]") -> Part),
    sig!("paper", flat(size: "Size", thickness: "Length" = "0mm") -> Blank),
    sig!("paper", bifold(panel: "Size") -> Blank),
    sig!("paper", rect(at: "Point", size: "Size") -> Region),
    sig!("paper", disk(at: "Point", r: "Length") -> Region),
    sig!("paper", outset(area: "Region", amount: "Length") -> Region),
    sig!("paper", opposite(blank: "Blank", area: "Region") -> Region),
    sig!("side", front() -> Side),
    sig!("side", reverse() -> Side),
    sig!("draw", knockout(area: "Region") -> Layer),
    sig!("code", variable(id: "Text", area: "Region", field: "Text", format: "CodeFormat", angle: "Angle" = "0deg") -> Layer),
    sig!("tool", trace(recipe: "Text", paths: "[Path]", side: "Side" = "side.front()", id: "Text" = ?) -> Step),
    sig!("finish", solid(area: "Region") -> Coverage),
    sig!("finish", level(area: "Region", value: "Real") -> Coverage),
    sig!("finish", union(a: "Coverage", b: "Coverage") -> Coverage),
    sig!("finish", intersect(a: "Coverage", b: "Coverage") -> Coverage),
    sig!("finish", subtract(a: "Coverage", b: "Coverage") -> Coverage),
    sig!("finish", cover(recipe: "Text", mask: "Coverage", side: "Side" = "side.front()", id: "Text" = ?) -> Step),
    sig!("finish", varnish(area: "Region", side: "Side" = "side.front()", id: "Text" = ?) -> Step),
    sig!("finish", ink(ink: "Ink", mask: "Coverage", under: "Bool", side: "Side" = "side.front()", id: "Text" = ?) -> Step),
    sig!("code", qr() -> CodeFormat),
    sig!("code", later(id: "Text", area: "Region", field: "Text", format: "CodeFormat", side: "Side" = "side.front()", angle: "Angle" = "0deg") -> Step),
    sig!("step", after(later: "Step", earlier: "Step") -> Step),
    sig!("rule", no_ink(area: "Region", before: "Step" = ?, except: "[Ink]" = "[]", side: "Side" = ?) -> Check),
    sig!("rule", no_varnish(area: "Region", before: "Step" = ?, side: "Side" = ?) -> Check),
    sig!("rule", solid_ink(area: "Region", ink: "Ink", before: "Step" = ?, side: "Side" = ?) -> Check),
    sig!("fit", contact(local: "Int", other: "Text", face: "Int", separation: "Length" = "0mm") -> Check),
    sig!("form", fold(faces: "[Region]", joints: "[Joint]" = "[]",
        thickness: "Length" = "0mm", radius: "Length" = "0mm") -> Blank),
    sig!("form", develop(faces: "[Region]", joints: "[Joint]", thickness: "Length",
        radius: "Length", corners: "Text" = "\"strict\"") -> Blank),
    sig!("form", cylinder(a: "Int", b: "Int", width: "Length", angle: "Angle",
        mark: "Text" = "\"\"") -> Joint),
    sig!("form", pose(blank: "Blank", angles: "[(Int, Int, Angle)]") -> Blank),
    sig!("form", point(blank: "Blank", face: "Int", p: "Point") -> Point),
    sig!("form", place(blank: "Blank", face: "Int", layer: "Layer") -> Layer),
    sig!("fit", gap(inner: "Int", outer: "Int", clearance: "Length") -> Check),
    sig!("fit", bond(inner: "Int", outer: "Int", area: "Region", separation: "Length" = "0mm") -> Check),
    sig!("draw", line(to: "Point") -> Segment),
    sig!("draw", cubic(c1: "Point", c2: "Point", to: "Point") -> Segment),
    sig!("draw", arc(center: "Point", to: "Point", ccw: "Bool" = "true") -> Segment),
    sig!("draw", path(start: "Point", segments: "[Segment]", closed: "Bool" = "false") -> Path),
    sig!("draw", fill(region: "Region", color: "Color", overprint: "Bool" = "false") -> Layer),
    sig!("draw", stroke(path: "Path", color: "Color", width: "Length", overprint: "Bool" = "false") -> Layer),
    sig!("draw", clip(region: "Region", layer: "Layer") -> Layer),
    sig!("draw", group(layers: "[Layer]", opacity: "Real" = "1.0") -> Layer),
    sig!("draw", transform(layer: "Layer", matrix: "Matrix") -> Layer),
    sig!("draw", bleed(layer: "Layer", edges: "[Path]" = ?, id: "Text" = ?) -> Layer),
    sig!("color", black() -> Color),
    sig!("color", rgb(hex: "Text") -> Color),
    sig!("color", lab(l: "Real", a: "Real", b: "Real") -> Color),
    sig!("color", ink(name: "Text", alternate: "Color" = ?) -> Ink),
    sig!("color", tint(parts: "[(Ink, Real)]") -> Color),
    sig!("art", svg(file: "Text", size: "Size" = ?) -> Graphic),
    sig!("art", pages(file: "Text") -> "[Graphic]"),
    sig!("art", frame(size: "Size", layers: "[Layer]") -> Graphic),
    sig!("art", raster(file: "Text", size: "Size") -> Graphic),
    sig!("art", typst(file: "Text", size: "Size" = ?, params: "[(Text, Text)]" = "[]",
        inputs: "[Text]" = "[]") -> Graphic),
    sig!("math", real(n: "Int") -> Real),
    sig!("math", sin(a: "Angle") -> Real),
    sig!("math", cos(a: "Angle") -> Real),
    sig!("math", sqrt(x: "Real") -> Real),
];

pub(crate) fn lookup(module: &str, name: &str) -> Option<&'static Builtin> {
    BUILTINS
        .iter()
        .find(|f| f.module == module && f.name == name)
}

impl Builtin {
    pub(super) fn signature(&self) -> Signature {
        Signature {
            params: self
                .params
                .iter()
                .map(|p| (p.0.to_owned(), ty(p.1)))
                .collect(),
            generics: usize::from(
                self.params
                    .iter()
                    .any(|p| matches!(p.1, "T" | "[T]" | "[[T]]")),
            ),
            required: self
                .params
                .iter()
                .take_while(|p| matches!(p.2, DefaultValue::Required))
                .count(),
            result: ty(self.result),
        }
    }

    pub(crate) fn parameters(&self) -> impl Iterator<Item = (&'static str, String, bool)> {
        self.params.iter().map(|&(p, ty, default)| {
            let label = match default {
                _ if ty.is_empty() => p.to_owned(),
                DefaultValue::Required => format!("{p}: {ty}"),
                DefaultValue::Omitted => format!("{p}: {ty}?"),
                DefaultValue::Literal(value) => format!("{p}: {ty} = {value}"),
            };
            (p, label, matches!(default, DefaultValue::Required))
        })
    }
    pub(crate) fn label(&self) -> String {
        let params = self
            .parameters()
            .map(|(_, label, _)| label)
            .collect::<Vec<_>>()
            .join(", ");
        let dot = if self.module.is_empty() { "" } else { "." };
        format!(
            "{}{dot}{}({params}): {}",
            self.module, self.name, self.result
        )
    }
}

pub(super) fn module_exists(name: &str) -> bool {
    BUILTINS.iter().any(|f| f.module == name)
}

pub(super) fn ty(label: &str) -> Ty {
    if let Some(inner) = label.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return Ty::array(ty(inner));
    }
    if let Some(inner) = label.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        return Ty::Tuple(inner.split(", ").map(ty).collect());
    }
    if label == "T" {
        return Ty::Param(0);
    }
    if label.is_empty() {
        return Ty::Hole;
    }
    Ty::named(label).expect("registered standard type")
}
