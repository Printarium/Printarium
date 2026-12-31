//! Function notes shared by hover, completion and parameter hints. Signatures,
//! required argument names and default values come from the compiler.
use crate::ast::Span;
use crate::loader::Module;
use serde_json::{Value, json};

#[rustfmt::skip]
fn reference(key:&str)->Option<(&'static str,Option<&'static str>)>{
    Some(match key {
        "len" => ("Count the elements of an array.", Some("[2mm, 5mm]")),
        "reverse" => ("Return the array in reverse order.", Some("[1, 2, 3]")),
        "repeat" => ("Create an array of count identical values.", Some("3mm, 2")),
        "text" => ("Format an integer, real number or Boolean, or keep an existing string.", Some("true")),
        "range" => ("Generate integers from zero up to, but excluding, n.", Some("4")),
        "append" => ("Return the array with one extra item at the end.", Some("[1, 2], 3")),
        "concat" => ("Flatten one level of nested arrays.", Some("[[1], [2, 3]]")),
        "all" => ("Test every Boolean. An empty array returns true.", Some("[true, false]")),
        "min" => ("Return the smaller of two quantities of the same type.", Some("8mm, 2mm")),
        "max" => ("Return the larger of two quantities of the same type.", Some("8mm, 2mm")),
        "inMM" => ("Convert a length to a real number in millimetres.", Some("72pt")),
        "point" => ("Make a two-dimensional position from horizontal and vertical lengths.", Some("5mm, 10mm")),
        "size" => ("Pair a width and a height. Supply lengths in mm or pt.", Some("80mm, 50mm")),
        "color.black" => ("Use solid process Black.", Some("")),
        "art.pages" => ("Load the pages of a PDF or Typst document in reading order. Indexing starts at zero.", Some("\"book.pdf\"")),
        "art.typst" => ("Typeset a Typst fragment at natural size or in the supplied frame.", Some("\"label.typ\"")),
        "paper.join" => ("Join two face indices at a fold angle. Supply mark to name the crease.", None),
        "part" => ("Attach artwork, production steps and checks to a blank. Front and reverse are separate reading sides.", Some("flat(size(80mm, 50mm)), front = []")),
        "paper.add" => ("Append artwork, marks or checks to an existing part.", None),
        "instance" => ("Give a part a unique assembly key and an optional spatial pose.", None),
        "paper.flat" | "flat" => ("Make one rectangular face at the origin with positive dimensions and optional stock thickness.", Some("size(80mm, 50mm), thickness = 0.3mm")),
        "paper.bifold" | "bifold" => ("Make two equal side-by-side panels with a 90° crease. The flat width is twice the panel width.", Some("size(40mm, 50mm)")),
        "paper.rect" | "rect" => ("Draw a rectangular region from its lower-left corner and positive dimensions.", Some("point(0mm, 0mm), size(30mm, 20mm)")),
        "paper.disk" | "disk" => ("Create a circular region at the given centre with a positive radius.", Some("point(10mm, 10mm), 3mm")),
        "paper.outset" => ("Expand a supported rectangle, rounded rectangle or disk by a nonnegative distance.", None),
        "paper.opposite" => ("Map an area on a blank to the reading coordinates of its opposite side.", None),
        "side.front" => ("Select the front reading side.", Some("")),
        "side.reverse" => ("Select the reverse reading side.", Some("")),
        "draw.knockout" => ("Remove underlying ink inside the specified area.", None),
        "code.variable" => ("Place a variable QR layer using a record field and a unique code ID.", None),
        "tool.trace" | "trace" => ("Create a production step that follows the supplied paths on one side.", Some("\"perforate\", contours(rect(point(0mm, 0mm), size(20mm, 10mm)))")),
        "finish.solid" => ("Cover the whole region at full strength.", None),
        "finish.level" => ("Set a uniform coverage level over a region.", None),
        "finish.union" => ("Combine two coverage masks using a + b − ab.", None),
        "finish.intersect" => ("Multiply the two coverages at each point.", None),
        "finish.subtract" => ("Keep coverage a × (1 − b) at each point.", None),
        "finish.cover" => ("Create a named finishing step using a coverage mask.", None),
        "finish.varnish" => ("Apply solid varnish to an area, on the front by default.", Some("disk(point(10mm, 10mm), 3mm)")),
        "finish.ink" => ("Apply a named ink through a mask. Set under to control its order relative to artwork.", None),
        "code.qr" => ("Select the QR code format.", Some("")),
        "code.later" => ("Create a deferred code step that reads a named record field at build time.", None),
        "step.after" => ("Require the earlier production step to precede the later one.", None),
        "rule.no_ink" => ("Check that an area has no deposited ink except explicitly allowed inks.", None),
        "rule.no_varnish" => ("Require an area to stay free of varnish.", None),
        "rule.solid_ink" => ("Require full coverage of one ink throughout a region.", None),
        "fit.contact" | "contact" => ("Check the separation between a local face and a face on another instance.", None),
        "form.fold" => ("Join existing flat face regions into a blank with optional thickness and bend radius.", None),
        "form.develop" => ("Develop finished face dimensions into a flat blank, accounting for bends.", None),
        "form.cylinder" => ("Connect two face indices with a cylindrical bend of the specified width and angle.", None),
        "form.pose" => ("Set joint angles on a blank while retaining its flat geometry.", None),
        "form.point" => ("Map a point from a numbered face to the developed blank.", None),
        "form.place" => ("Map a drawing from a numbered face to the developed blank.", None),
        "fit.gap" | "clearance" => ("Check the minimum clearance between two faces of the same blank.", None),
        "fit.bond" | "bond" => ("Check separation across a bonding area between two faces.", None),
        "draw.line" | "line" => ("Add a straight segment from the current path position to the endpoint.", Some("point(10mm, 0mm)")),
        "draw.cubic" | "cubic" => ("Add a cubic Bézier segment with two control points and an endpoint.", None),
        "draw.arc" => ("Add a circular arc about the centre. Counterclockwise is the default.", None),
        "draw.path" | "path" => ("Build a path from a starting point and ordered segments. Set closed for a contour.", Some("point(0mm, 0mm), [line(point(10mm, 0mm))]")),
        "draw.fill" | "fill" => ("Paint a region with a color and return an artwork layer.", Some("disk(point(10mm, 10mm), 3mm), color.black()")),
        "draw.stroke" => ("Paint along a path with a positive stroke width.", None),
        "draw.clip" | "clip" => ("Restrict the visible part of a layer to a region.", None),
        "draw.group" => ("Combine layers in drawing order with a shared opacity.", None),
        "draw.transform" => ("Apply a six-component affine matrix to a layer. The last two values are lengths.", None),
        "draw.bleed" => ("Extend artwork across selected edges for trimming.", None),
        "color.rgb" | "rgb" => ("Specify sRGB as six hexadecimal digits. The swatch edits only the hex value.", Some("\"#12659A\"")),
        "color.lab" => ("Specify a Lab appearance. Lightness must be between 0 and 100.", Some("50.0, 0.0, 0.0")),
        "color.ink" => ("Declare an ink by its exact plate name, with an optional alternate appearance.", Some("\"Lake Blue\", rgb(\"#12659A\")")),
        "color.tint" => ("Mix named inks with tint values between 0 and 1.", None),
        "art.svg" => ("Read an SVG at its physical size or override its viewport.", Some("\"logo.svg\"")),
        "art.frame" | "frame" => ("Clip layers to a rectangle at the origin. An empty array makes a blank graphic.", Some("size(80mm, 50mm), []")),
        "art.raster" => ("Place a bitmap at the supplied physical size.", Some("\"photo.png\", size(50mm, 30mm)")),
        "math.real" => ("Convert an integer to a real number.", Some("3")),
        "math.sin" => ("Return the sine of an angle.", Some("30deg")),
        "math.cos" => ("Return the cosine of an angle.", Some("60deg")),
        "math.sqrt" => ("Return the square root of a nonnegative real number.", Some("4.0")),
        "panel" => ("Define a named rectangular panel by its position and dimensions.", Some("\"front\", 0mm, 0mm, 80mm, 50mm")),
        "hinge" => ("Connect two named panels with an angle and optional mark.", Some("\"left\", \"right\", 90deg")),
        "develop" => ("Lay out named panels and seams using stock thickness and bend radius.", None),
        "face" => ("Look up a named panel on a developed blank.", None),
        "locate" => ("Map a point on a named face to the developed design.", None),
        "on" => ("Place a layer on a named face.", None),
        "tile" => ("Keep artwork and marks together as a reusable placement.", None),
        "place" => ("Position a tile on the front of a sheet. A unique key prefixes its marks and data fields.", None),
        "blank" => ("Build one face from an outer region and optional holes.", None),
        "contours" => ("Return the boundary paths of a region.", None),
        "at" => ("Translate a layer by a two-dimensional offset.", None),
        "spot" => ("Create a full-strength spot color. The name identifies the separation and the hex value sets its sRGB preview.", Some("\"Lake Blue\", \"#12659A\"")),
        "param" => ("Make a name and value pair for a Typst input.", Some("\"title\", \"Open\"")),
        "mask" => ("Apply solid coverage under a recipe name. The white recipe uses a White ink underlay.", None),
        "coding" => ("Place a QR step using the same text for its ID and record field.", None),
        "crease" => ("Join two named panels with a crease, folded to 90° by default.", Some("\"left\", \"right\"")),
        "axis" => ("Build a direction from three real components.", Some("1.0, 0.0, 0.0")),
        "point3" => ("Build a spatial point from three lengths.", Some("0mm, 0mm, 4mm")),
        "pose3" => ("Define a spatial frame by its origin and the directions of its X and Y axes.", None),
        "align.center" => ("Centre the graphic by its trim without scaling.", None),
        "align.fit" => ("Scale uniformly until the entire trim fits the target rectangle.", None),
        "align.cover" => ("Fill the rectangle at a uniform scale and clip the excess.", None),
        "align.matrix" => ("Return the transform that centres the scaled trim in the target rectangle.", None),
        "align.scale_for" => ("Calculate the scale for a contain or cover placement.", None),
        "grid.cell" => ("Find a cell that fits the largest width and height of the supplied graphics.", None),
        "grid.place" => ("Arrange graphics in a fixed number of columns with horizontal and vertical gaps.", None),
        "duplex.turn" => ("Reverse each row of backs for a turn about the sheet’s vertical axis.", None),
        "duplex.pair" => ("Pair consecutive pages on the front and reverse of each part.", None),
        "saddle.order" => ("Return page index pairs for a left-bound saddle-stitched booklet.", Some("8")),
        "saddle.pad" => ("Add blank pages to reach a multiple of four.", None),
        "saddle.impose" => ("Arrange booklet pages on nested folded sheets.", None),
        "saddle.impose_with_creep" => ("Shift each successive sheet by a multiple of the supplied increment.", None),
        "perfect.spine" => ("Calculate spine width from the book block.", None),
        "perfect.cover" => ("Construct the cover layout for a perfect-bound book.", None),
        "pose.translate" => ("Create a pose with a translated origin and unchanged axes.", None),
        "pose.dot" => ("Return the dot product of two directions.", None),
        "pose.shift" => ("Project a spatial point onto a direction.", None),
        "pose.compose" => ("Express the local frame in its parent frame.", None),
        "sleeve.blank" => ("Develop a rectangular sleeve from its panel dimensions.", None),
        _ => return None,
    })
}

fn comment(source: &str, offset: usize) -> String {
    let before = &source[..offset];
    let mut lines: Vec<_> = before
        .trim_end_matches([' ', '\t'])
        .lines()
        .rev()
        .map_while(|s| s.trim_start_matches('\u{feff}').trim().strip_prefix("//"))
        .take(32)
        .map(|s| s.trim_start_matches('/').trim_start())
        .collect();
    lines.reverse();
    let mut text = lines.join("\n");
    text.truncate(text.floor_char_boundary(4096));
    text
}

fn qualified(module: &str, name: &str) -> String {
    if module.is_empty() {
        name.to_owned()
    } else {
        format!("{module}.{name}")
    }
}

pub(super) struct Notes {
    summary: String,
    example: String,
}

impl Notes {
    pub(super) fn plain(&self) -> String {
        format!("{}\n\nExample\n{}", self.summary, self.example)
    }

    pub(super) fn hover(&self, signature: &str, markdown: bool) -> Value {
        if !markdown {
            return json!({"kind":"plaintext","value":format!("{signature}\n\n{}",self.plain())});
        }
        // Treat project-authored comments as literal text. Never create links
        // or executable Markdown from a source comment or default argument.
        let mut body = String::new();
        for c in self.summary.chars() {
            if "\\`*_{}[]()<>#!|~".contains(c) {
                body.push('\\')
            }
            body.push(c)
        }
        let code = signature.replace("```", "``\u{200b}`");
        let text = format!(
            "```pf\n{code}\n```\n\n{body}\n\n**Example**\n\n```pf\n{}\n```",
            self.example
        );
        json!({"kind":"markdown","value":text})
    }
}

pub(super) fn notes<'a>(
    module: &str,
    name: &str,
    decl: Option<(&Module, Span, &str)>,
    required: impl Iterator<Item = &'a str>,
) -> Option<Notes> {
    let (summary, example) = match decl {
        Some((m, span, _)) if !m.bundled => {
            let summary = comment(&m.source, span.start);
            if summary.is_empty() {
                return None;
            }
            (summary, None)
        }
        _ => {
            // Look up documentation by the exported name. The example below
            // must still use the spelling available in the importing module.
            let (namespace, original) = match decl {
                Some((m, _, original)) => {
                    let stem = m.path.file_stem()?.to_str()?;
                    (if stem == "@prelude" { "" } else { stem }, original)
                }
                _ => (module, name),
            };
            let (summary, example) = reference(&qualified(namespace, original))?;
            (summary.to_owned(), example)
        }
    };
    let args = example
        .map(str::to_owned)
        .unwrap_or_else(|| required.collect::<Vec<_>>().join(", "));
    let example = format!("{}({args})", qualified(module, name));
    Some(Notes { summary, example })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{check, loader, syntax};

    #[test]
    fn every_public_library_function_has_notes_and_examples_type_check() {
        let mut examples = String::new();
        let mut verify = |module: &str, name: &str| {
            let key = qualified(module, name);
            let (_, example) = reference(&key).unwrap_or_else(|| panic!("missing notes for {key}"));
            if let Some(args) = example {
                examples.push_str(&format!("sample{} = {key}({args})\n", examples.len()));
            }
        };
        for builtin in check::BUILTINS {
            verify(builtin.module, builtin.name)
        }
        let mut imports = String::new();
        for (path, source) in loader::LIBRARY
            .iter()
            .copied()
            .chain([("@prelude.pf", include_str!("../../library/prelude.pf"))])
        {
            let stem = std::path::Path::new(path)
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap();
            if stem != "@prelude" {
                imports.push_str(&format!("import {}\n", loader::module_name(path)));
            }
            for function in syntax::parse(source)
                .unwrap()
                .functions
                .into_iter()
                .filter(|f| f.public)
            {
                verify(if stem == "@prelude" { "" } else { stem }, &function.name)
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("examples.pf");
        std::fs::write(&path, format!("{imports}{examples}emit []")).unwrap();
        let program = loader::load(&path, None).unwrap();
        check::check(&program).unwrap();
    }
}
