//! Interpret colour operators in the graphics state of each Form invocation.
//! Only a painting operation consumes a colour. An alternate is never an ink.
use lopdf::{
    Dictionary, Document, Object, ObjectId, Stream,
    content::{Content, Operation},
    dictionary,
};
use std::collections::BTreeSet;

type Result<T> = std::result::Result<T, String>;

pub(super) fn collect(doc: &Document, root: ObjectId, inks: &mut BTreeSet<String>) -> Result<()> {
    let empty = Dictionary::new();
    let mut job = Job::new(doc, None);
    job.form(root, &empty, State::default())?;
    inks.extend(job.inks);
    Ok(())
}

pub(super) fn project(doc: &mut Document, root: ObjectId, plate: &str) -> Result<()> {
    let empty = Dictionary::new();
    let mut job = Job::new(doc, Some(plate));
    job.form(root, &empty, State::default())?;
    // Commit only after the whole graph has passed. The original children
    // can be shared by other forms, so only the embedded root is replaced.
    for (id, stream) in job.forms {
        doc.max_id = doc.max_id.max(id.0);
        doc.objects.insert(id, stream.into());
    }
    Ok(())
}

fn error(e: impl std::fmt::Display) -> String {
    format!("could not parse PDF for color separation: {e}")
}

fn value<'a>(doc: &'a Document, obj: &'a Object) -> Result<&'a Object> {
    doc.dereference(obj).map(|(_, o)| o).map_err(error)
}

fn resource<'a>(
    doc: &'a Document,
    scope: &'a Dictionary,
    kind: &[u8],
    name: &[u8],
) -> Result<&'a Object> {
    scope
        .get_deref(kind, doc)
        .and_then(Object::as_dict)
        .and_then(|d| d.get(name))
        .map_err(error)
}

fn number(obj: &Object) -> Result<f64> {
    let n = obj.as_float_f64().map_err(error)?;
    if !(0.0..=1.0).contains(&n) {
        return Err("PDF color components and opacity must be between 0 and 1".into());
    }
    Ok(n)
}

#[derive(Clone)]
enum Space<'a> {
    Gray,
    Cmyk,
    Named(Vec<&'a str>),
    Other(String),
}

impl<'a> Space<'a> {
    fn read(doc: &'a Document, scope: &'a Dictionary, name: &[u8]) -> Result<Self> {
        let (kind, args) = match name {
            b"DeviceGray" | b"DeviceCMYK" | b"DeviceRGB" | b"Pattern" => (name, &[][..]),
            _ => match value(doc, resource(doc, scope, b"ColorSpace", name)?)? {
                Object::Array(a) if !a.is_empty() => {
                    (value(doc, &a[0])?.as_name().map_err(error)?, &a[1..])
                }
                obj => (obj.as_name().map_err(error)?, &[][..]),
            },
        };
        let entries = match (kind, args) {
            (b"DeviceGray", []) => return Ok(Self::Gray),
            (b"DeviceCMYK", []) => return Ok(Self::Cmyk),
            (b"Separation", [ink, _, _]) => std::slice::from_ref(ink),
            (b"DeviceN", [names, _, _] | [names, _, _, _]) => {
                value(doc, names)?.as_array().map_err(error)?.as_slice()
            }
            _ => return Ok(Self::Other(String::from_utf8_lossy(kind).into_owned())),
        };
        // The importer already validated ink names, uniqueness and count.
        let names = entries
            .iter()
            .map(|o| {
                let bytes = value(doc, o)?.as_name().map_err(error)?;
                std::str::from_utf8(bytes)
                    .map_err(|_| "PDF colorant name must be UTF-8".to_string())
            })
            .collect::<Result<_>>()?;
        Ok(Self::Named(names))
    }

    fn names(&self) -> &[&str] {
        match self {
            Self::Gray => &["Black"],
            Self::Cmyk => &crate::ir::PROCESS,
            Self::Named(names) => names,
            Self::Other(_) => &[],
        }
    }
}

#[derive(Clone)]
struct Paint<'a> {
    space: Space<'a>,
    tints: Vec<f64>,
    alpha: f64,
}

impl Default for Paint<'_> {
    fn default() -> Self {
        Self {
            space: Space::Gray,
            tints: vec![1.],
            alpha: 1.,
        }
    }
}

impl<'a> Paint<'a> {
    fn set(&mut self, doc: &'a Document, scope: &'a Dictionary, op: &Operation) -> Result<()> {
        let args = &op.operands;
        match op.operator.as_str() {
            "cs" | "CS" => {
                self.space = Space::read(doc, scope, key(op)?)?;
                self.tints = match self.space {
                    Space::Cmyk => vec![0., 0., 0., 1.],
                    _ => vec![1.; self.space.names().len()],
                };
                return Ok(());
            }
            "g" | "G" => self.space = Space::Gray,
            "k" | "K" => self.space = Space::Cmyk,
            "rg" | "RG" => self.space = Space::Other("DeviceRGB".into()),
            _ => (),
        }
        if matches!(self.space, Space::Other(_)) {
            return Ok(());
        }
        if args.len() != self.space.names().len() {
            return Err("incorrect number of PDF color components".into());
        }
        self.tints = args.iter().map(number).collect::<Result<_>>()?;
        if matches!(self.space, Space::Gray) {
            self.tints[0] = 1. - self.tints[0];
        }
        Ok(())
    }

    fn gray(&self, plate: &str, stroke: bool) -> Operation {
        let tint = self
            .space
            .names()
            .iter()
            .position(|&name| name == plate)
            .map_or(0., |i| self.tints[i]);
        Operation::new(if stroke { "G" } else { "g" }, vec![(1. - tint).into()])
    }

    fn mark(&self, inks: &mut BTreeSet<String>) -> Result<()> {
        if self.alpha == 0. {
            return Ok(());
        }
        if let Space::Other(kind) = &self.space {
            return Err(format!(
                "PDF separation requires explicit ink values for color space {kind}"
            ));
        }
        for (&name, &tint) in self.space.names().iter().zip(&self.tints) {
            if tint > 0. && !inks.contains(name) {
                inks.insert(name.to_owned());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Default)]
struct State<'a> {
    fill: Paint<'a>,
    stroke: Paint<'a>,
    mode: i64,
    hidden: bool,
}

impl State<'_> {
    fn mark(&self, op: &str, inks: &mut BTreeSet<String>) -> Result<()> {
        let mode = match op {
            "f" | "F" | "f*" => 0,
            "S" | "s" => 1,
            "B" | "B*" | "b" | "b*" => 2,
            _ => self.mode % 4, // 4–7 also clip, without changing which colours are drawn.
        };
        if !self.hidden && matches!(mode, 0 | 2) {
            self.fill.mark(inks)?;
        }
        if !self.hidden && matches!(mode, 1 | 2) {
            self.stroke.mark(inks)?;
        }
        Ok(())
    }

    fn apply(&mut self, doc: &Document, dict: &Dictionary) -> Result<()> {
        for (key, raw) in dict.iter() {
            let v = value(doc, raw)?;
            match key.as_slice() {
                b"Type" | b"LW" | b"LC" | b"LJ" | b"ML" | b"D" | b"FL" | b"SA" | b"TK" => (),
                b"ca" => self.fill.alpha = number(v)?,
                b"CA" => self.stroke.alpha = number(v)?,
                b"BM" if matches!(v.as_name(), Ok(b"Normal")) => (),
                b"SMask" if matches!(v.as_name(), Ok(b"None")) => (),
                b"AIS" | b"op" | b"OP" if matches!(v, Object::Boolean(false)) => (),
                b"OPM" if matches!(v, Object::Integer(0)) => (),
                b"OP" | b"op" | b"OPM" => {
                    return Err(
                        "PDF separation does not support imported overprint settings".into(),
                    );
                }
                _ => {
                    return Err(format!(
                        "unsupported graphics state /{} in PDF separation",
                        String::from_utf8_lossy(key)
                    ));
                }
            }
        }
        Ok(())
    }
}

fn key(op: &Operation) -> Result<&[u8]> {
    op.operands
        .first()
        .ok_or("missing PDF resource name")?
        .as_name()
        .map_err(error)
}

fn form_dictionary(
    doc: &Document,
    input: &Dictionary,
    state: &mut State<'_>,
) -> Result<Dictionary> {
    let mut dict = dictionary! {"Type"=>"XObject","Subtype"=>"Form"};
    for field in ["BBox", "Matrix"] {
        if let Ok(o) = input.get(field.as_bytes()) {
            dict.set(field, o.clone());
        }
    }
    if input.has(b"Group") {
        let group = input
            .get_deref(b"Group", doc)
            .and_then(Object::as_dict)
            .map_err(error)?;
        if !matches!(
            group.get_deref(b"S", doc).and_then(Object::as_name),
            Ok(b"Transparency")
        ) {
            return Err("unsupported group type in PDF separation".into());
        }
        let mut gray = dictionary! {"S"=>"Transparency","CS"=>"DeviceGray"};
        for field in ["I", "K"] {
            if group.has(field.as_bytes()) {
                let flag = group
                    .get_deref(field.as_bytes(), doc)
                    .and_then(Object::as_bool)
                    .map_err(error)?;
                gray.set(field, flag);
            }
        }
        dict.set("Group", gray);
        // A transparency group composites once with the caller's nonstroking
        // alpha. Both alphas start at 1 inside its content stream.
        state.hidden |= state.fill.alpha == 0.;
        state.fill.alpha = 1.;
        state.stroke.alpha = 1.;
    }
    Ok(dict)
}

struct Job<'a> {
    doc: &'a Document,
    plate: Option<&'a str>,
    inks: BTreeSet<String>,
    path: Vec<ObjectId>,
    forms: Vec<(ObjectId, Stream)>,
    remaining: usize,
    output: usize,
}

impl<'a> Job<'a> {
    fn new(doc: &'a Document, plate: Option<&'a str>) -> Self {
        Self {
            doc,
            plate,
            inks: BTreeSet::new(),
            path: Vec::new(),
            forms: Vec::new(),
            remaining: 32 * 1024 * 1024,
            output: 64 * 1024 * 1024,
        }
    }

    // Encode incrementally to avoid a large Vec<Operation> on dense streams.
    fn write(&mut self, out: &mut Vec<u8>, op: Operation) -> Result<()> {
        let start = out.len();
        for arg in &op.operands {
            lopdf::Writer::write_object(out, arg).map_err(error)?;
            out.push(b' ');
        }
        out.extend_from_slice(op.operator.as_bytes());
        out.push(b'\n');
        self.output = self
            .output
            .checked_sub(out.len() - start)
            .ok_or("PDF separation content stream exceeds the size limit")?;
        Ok(())
    }

    fn form(
        &mut self,
        id: ObjectId,
        page: &'a Dictionary,
        mut state: State<'a>,
    ) -> Result<ObjectId> {
        if self.path.len() >= 64 || self.path.contains(&id) {
            return Err("cyclic or deeply nested PDF form in color separation".into());
        }
        let root = self.path.is_empty();
        self.path.push(id);
        let doc = self.doc;
        let src = doc
            .get_object(id)
            .and_then(Object::as_stream)
            .map_err(error)?;
        if !matches!(
            src.dict
                .get_deref(b"Subtype", doc)
                .and_then(Object::as_name),
            Ok(b"Form")
        ) {
            return Err("PDF separation does not support images or other non-Form XObjects".into());
        }
        let scope = if src.dict.has(b"Resources") {
            src.dict
                .get_deref(b"Resources", doc)
                .and_then(Object::as_dict)
                .map_err(error)?
        } else {
            page
        };
        let page = if root { scope } else { page };
        if scope.has(b"ColorSpace") {
            let colors = scope
                .get_deref(b"ColorSpace", doc)
                .and_then(Object::as_dict)
                .map_err(error)?;
            if colors.has(b"DefaultGray") || colors.has(b"DefaultCMYK") {
                return Err("PDF separation requires unchanged default device color spaces".into());
            }
        }
        let mut dict = form_dictionary(doc, &src.dict, &mut state)?;

        // Reused forms may inherit different colours. Bound the expanded
        // graph, including calls to empty forms, not only the source bytes.
        self.remaining = self
            .remaining
            .checked_sub(1024)
            .ok_or("PDF separation exceeds the form expansion budget")?;
        let bytes = src
            .get_plain_content_with_limit(self.remaining)
            .map_err(error)?;
        self.remaining -= bytes.len();
        let mut stack = Vec::new();
        let mut out = Vec::new();
        let mut objects = Dictionary::new();
        let mut fonts = Dictionary::new();
        let mut states = Dictionary::new();
        let mut properties = Dictionary::new();
        if root && let Some(plate) = self.plate {
            self.write(&mut out, state.fill.gray(plate, false))?;
            self.write(&mut out, state.stroke.gray(plate, true))?;
        }
        for item in Content::decode_iter(&bytes) {
            let mut op = item.map_err(error)?;
            let name = op.operator.as_str();
            match name {
                "g" | "G" | "k" | "K" | "rg" | "RG" | "cs" | "CS" | "scn" | "SCN" | "sc" | "SC" => {
                    let stroke = name.as_bytes()[0].is_ascii_uppercase();
                    let paint = if stroke {
                        &mut state.stroke
                    } else {
                        &mut state.fill
                    };
                    paint.set(doc, scope, &op)?;
                    if let Some(plate) = self.plate {
                        op = paint.gray(plate, stroke);
                    }
                }
                "q" => {
                    if stack.len() >= 256 {
                        return Err("PDF separation graphics state stack is too deep".into());
                    }
                    stack.push(state.clone());
                }
                "Q" => {
                    state = stack
                        .pop()
                        .ok_or("unmatched Q in PDF separation, expected a preceding q")?
                }
                "Tr" => {
                    state.mode = op
                        .operands
                        .first()
                        .ok_or("missing PDF text rendering mode")?
                        .as_i64()
                        .map_err(error)?;
                    if !(0..=7).contains(&state.mode) {
                        return Err("invalid PDF text rendering mode".into());
                    }
                }
                "Tf" => {
                    let n = key(&op)?;
                    let font = resource(doc, scope, b"Font", n)?;
                    let d = value(doc, font)?.as_dict().map_err(error)?;
                    if matches!(
                        d.get_deref(b"Subtype", doc).and_then(Object::as_name),
                        Ok(b"Type3")
                    ) {
                        return Err("PDF separation does not support Type 3 glyph streams".into());
                    }
                    if self.plate.is_some() && !fonts.has(n) {
                        fonts.set(n, font.clone());
                    }
                }
                "gs" => {
                    let n = key(&op)?;
                    let gs = resource(doc, scope, b"ExtGState", n)?;
                    state.apply(doc, value(doc, gs)?.as_dict().map_err(error)?)?;
                    if self.plate.is_some() && !states.has(n) {
                        states.set(n, gs.clone());
                    }
                }
                "BDC" | "DP" => {
                    if let Some(Object::Name(n)) = op.operands.get(1) {
                        let property = resource(doc, scope, b"Properties", n)?;
                        if self.plate.is_some() && !properties.has(n) {
                            properties.set(n.as_slice(), property.clone());
                        }
                    }
                }
                "Do" => {
                    let child = resource(doc, scope, b"XObject", key(&op)?)?
                        .as_reference()
                        .map_err(error)?;
                    let target = self.form(child, page, state.clone())?;
                    if self.plate.is_some() {
                        let n = format!("F{}", target.0);
                        objects.set(n.as_str(), target);
                        op.operands = vec![Object::Name(n.into_bytes())];
                    }
                }
                "f" | "F" | "f*" | "S" | "s" | "B" | "B*" | "b" | "b*" | "Tj" | "TJ" | "'"
                | "\"" => state.mark(name, &mut self.inks)?,
                "cm" | "w" | "J" | "j" | "M" | "d" | "ri" | "i" | "m" | "l" | "c" | "v" | "y"
                | "h" | "re" | "n" | "W" | "W*" | "BT" | "ET" | "Tc" | "Tw" | "Tz" | "TL"
                | "Ts" | "Td" | "TD" | "Tm" | "T*" | "MP" | "BMC" | "EMC" | "BX" | "EX" => (),
                _ => {
                    return Err(format!(
                        "unsupported drawing operator {name} in PDF separation"
                    ));
                }
            }
            if self.plate.is_some() {
                self.write(&mut out, op)?;
            }
        }
        self.path.pop();
        if !stack.is_empty() {
            return Err("unmatched q in PDF separation, expected a closing Q".into());
        }
        if self.plate.is_none() {
            return Ok(id);
        }
        let mut resources = Dictionary::new();
        for (name, d) in [
            ("XObject", objects),
            ("ExtGState", states),
            ("Font", fonts),
            ("Properties", properties),
        ] {
            if !d.is_empty() {
                resources.set(name, d);
            }
        }
        dict.set("Resources", resources);
        let target = if root {
            id
        } else {
            (
                doc.max_id
                    .checked_add(self.forms.len() as u32 + 1)
                    .ok_or("PDF object number out of range during separation")?,
                0,
            )
        };
        self.forms.push((target, Stream::new(dict, out)));
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(doc: &mut Document, res: Dictionary, ops: &str) -> ObjectId {
        doc.add_object(Stream::new(
            dictionary!{"Subtype"=>"Form", "Resources"=>res, "BBox"=>vec![0.into(),0.into(),10.into(),10.into()]},
            ops.as_bytes().to_vec(),
        ))
    }

    fn spot() -> Object {
        vec![
            "Separation".into(),
            "Printarium Red".into(),
            "DeviceRGB".into(),
            dictionary! {"FunctionType"=>2, "N"=>1}.into(),
        ]
        .into()
    }

    fn stream(doc: &Document, id: ObjectId) -> &Stream {
        doc.get_object(id).unwrap().as_stream().unwrap()
    }

    fn levels(doc: &Document, id: ObjectId, operator: &str) -> Vec<f64> {
        Content::decode(&stream(doc, id).content)
            .unwrap()
            .operations
            .iter()
            .filter(|op| op.operator == operator)
            .map(|op| op.operands[0].as_float_f64().unwrap())
            .collect()
    }

    #[test]
    fn typst_text_knocks_out_other_plates_without_using_the_rgb_alternate() {
        let mut doc = Document::new();
        let ink = doc.add_object(spot());
        let font = doc.add_object(dictionary! {"Subtype"=>"Type0"});
        let root = form(&mut doc,dictionary!{
            "ColorSpace"=>dictionary!{"c0"=>ink}, "Font"=>dictionary!{"f0"=>font}},
            "/Span << /MCID 0 >> BDC q 1 0 0 -1 0 10 cm /c0 cs 1 scn BT 0 Tr /f0 9 Tf [(A) 55 (B)] TJ ET Q EMC
             0 0 0 0.6784314 k BT /f0 5 Tf (K) Tj ET 0 0 0 0 k BT (W) Tj ET");
        let mut inks = BTreeSet::new();
        collect(&doc, root, &mut inks).unwrap();
        assert_eq!(
            inks,
            BTreeSet::from(["Black".into(), "Printarium Red".into()])
        );
        let mut red = doc.clone();
        project(&mut red, root, "Printarium Red").unwrap();
        assert_eq!(levels(&red, root, "g"), [1., 0., 0., 1., 1.]);
        project(&mut doc, root, "Black").unwrap();
        let grays = levels(&doc, root, "g");
        assert_eq!(&grays[..3], [0., 1., 1.]);
        assert!((grays[3] - 0.3215686).abs() < 1e-7);
        assert_eq!(grays[4], 1.);
        let s = stream(&doc, root);
        let res = s.dict.get(b"Resources").unwrap().as_dict().unwrap();
        assert!(!res.has(b"ColorSpace"));
        assert_eq!(
            resource(&doc, res, b"Font", b"f0")
                .unwrap()
                .as_reference()
                .unwrap(),
            font
        );
        assert!(
            Content::decode(&s.content)
                .unwrap()
                .operations
                .iter()
                .any(|op| op.operator == "TJ")
        );
    }

    #[test]
    fn scans_real_paint_with_stroke_text_mode_clip_and_saved_state() {
        let mut doc = Document::new();
        let device_n: Object = vec![
            "DeviceN".into(),
            Object::Array(vec!["Cyan".into(), "Red".into()]),
            "DeviceCMYK".into(),
            dictionary! {}.into(),
        ]
        .into();
        let root = form(
            &mut doc,
            dictionary! {"ColorSpace"=>dictionary!{"N"=>device_n, "unused"=>spot()}},
            "0 0 0 0 k 1 2 3 4 re f 1 0 0 rg 1 2 3 4 re W n
             /N CS 0 0.75 SCN BT 1 Tr (R) Tj ET q 0.5 g 1 2 3 4 re f Q
             1 0 1 0 k BT 3 Tr (Invisible) Tj ET 0 0 0 0 k 0 0 1 1 re f",
        );
        let mut inks = BTreeSet::new();
        collect(&doc, root, &mut inks).unwrap();
        assert_eq!(inks, BTreeSet::from(["Black".into(), "Red".into()]));
        project(&mut doc, root, "Red").unwrap();
        assert_eq!(levels(&doc, root, "G").last(), Some(&0.25));
    }

    #[test]
    fn a_shared_form_inherits_the_callers_colour_space() {
        let mut doc = Document::new();
        let child = form(&mut doc, dictionary! {}, "0.25 scn 1 2 3 4 re f");
        let src = stream(&doc, child).content.clone();
        let res = dictionary! {"XObject"=>dictionary!{"F"=>child}, "ColorSpace"=>dictionary!{"Red"=>spot()}};
        let root = form(&mut doc, res, "/DeviceGray cs /F Do /Red cs /F Do");
        project(&mut doc, root, "Black").unwrap();
        let forms = stream(&doc, root)
            .dict
            .get(b"Resources")
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"XObject")
            .unwrap()
            .as_dict()
            .unwrap();
        let grays: Vec<_> = forms
            .iter()
            .map(|(_, v)| levels(&doc, v.as_reference().unwrap(), "g")[0])
            .collect();
        assert_eq!(grays, [0.25, 1.]);
        assert_eq!(src, stream(&doc, child).content);
    }

    #[test]
    fn initial_cmyk_is_black_and_form_changes_are_local() {
        let mut doc = Document::new();
        let child = form(&mut doc, dictionary! {}, "0 0 1 1 re f 0 1 0 0 k");
        let root = form(
            &mut doc,
            dictionary! {"XObject"=>dictionary!{"F"=>child}},
            "/DeviceCMYK cs /F Do q 0 0 0 0 k 0 0 1 1 re f Q 0 0 1 1 re f",
        );
        let mut inks = BTreeSet::new();
        collect(&doc, root, &mut inks).unwrap();
        assert_eq!(inks, BTreeSet::from(["Black".into()]));
        project(&mut doc, root, "Black").unwrap();
        assert_eq!(levels(&doc, root, "g"), [0., 0., 1.]);
    }

    #[test]
    fn transparency_group_keeps_isolation_and_resets_stroke_alpha() {
        let mut doc = Document::new();
        let child = form(&mut doc, dictionary! {}, "0 0 1 1 re S");
        let s = doc.get_object_mut(child).unwrap().as_stream_mut().unwrap();
        s.dict.set(
            "Group",
            dictionary! {"S"=>"Transparency", "I"=>true, "CS"=>"DeviceCMYK"},
        );
        let root = form(
            &mut doc,
            dictionary! {"XObject"=>dictionary!{"F"=>child},
            "ExtGState"=>dictionary!{"Half"=>dictionary!{"ca"=>0.5,"CA"=>0}}},
            "/Half gs 1 0 0 0 K /F Do",
        );
        let mut inks = BTreeSet::new();
        collect(&doc, root, &mut inks).unwrap();
        assert_eq!(inks, BTreeSet::from(["Cyan".into()]));
        project(&mut doc, root, "Cyan").unwrap();
        let group = stream(&doc, (doc.max_id, 0))
            .dict
            .get(b"Group")
            .unwrap()
            .as_dict()
            .unwrap();
        assert_eq!(group.get(b"CS").unwrap().as_name().unwrap(), b"DeviceGray");
        assert!(group.get(b"I").unwrap().as_bool().unwrap());
    }

    #[test]
    fn repeated_form_calls_share_one_expansion_budget() {
        let mut doc = Document::new();
        let child = form(&mut doc, dictionary! {}, "");
        let root = form(
            &mut doc,
            dictionary! {"XObject"=>dictionary!{"F"=>child}},
            "/F Do /F Do",
        );
        let mut job = Job::new(&doc, None);
        job.remaining = 2500;
        let error = job
            .form(root, &Dictionary::new(), State::default())
            .unwrap_err();
        assert!(error.contains("budget"));
    }

    #[test]
    fn unsafe_or_unseparated_content_fails_before_mutation() {
        for (ops, reason) in [
            ("1 0 0 rg 1 2 3 4 re f", "DeviceRGB"),
            ("/Over gs 1 2 3 4 re f", "overprint"),
            ("q", "Q"),
            ("/Pattern cs /P scn 1 2 3 4 re f", "Pattern"),
            ("/F Do", "cyclic"),
            ("/Im Do", "images"),
            ("/P sh", "sh"),
        ] {
            let mut doc = Document::new();
            let image = doc.add_object(Stream::new(dictionary! {"Subtype"=>"Image"}, vec![]));
            let root = form(
                &mut doc,
                dictionary! {"ExtGState"=>dictionary!{"Over"=>dictionary!{"op"=>true}},
                "XObject"=>dictionary!{"F"=>(2,0),"Im"=>image}},
                ops,
            );
            let err = project(&mut doc, root, "Red").unwrap_err();
            assert!(err.contains(reason), "{err}");
            assert_eq!(&stream(&doc, root).content, ops.as_bytes());
        }
    }
}
