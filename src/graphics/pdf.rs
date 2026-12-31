//! Import one page as a Form XObject. The source content and rendering
//! resources stay in PDF coordinates; the form matrix maps them to PF mm.
use crate::ir::{Ink, Point};
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, Stream, dictionary};
use std::{collections::HashSet, num::NonZeroUsize, sync::Arc};

mod resources;
mod spots;
pub(crate) use spots::linear;
#[cfg(test)]
mod tests;

const LIMIT: usize = 32 * 1024 * 1024;

/// Effective boxes in bottom-left trim coordinates, after page rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageBoxes {
    pub size: Point,
    pub bounds: (Point, Point),
    pub bleed: (Point, Point),
}

impl PageBoxes {
    pub(crate) fn plain(size: Point) -> Self {
        Self {
            size,
            bounds: ((0, 0), size),
            bleed: ((0, 0), size),
        }
    }
}

/// One document and page index shared by all of its selections.
#[derive(Clone, Debug)]
pub(crate) struct Source {
    doc: Arc<Document>,
    pages: Arc<[ObjectId]>,
}

#[derive(Debug)]
pub struct Pdf {
    pub boxes: PageBoxes,
    /// Unknown or joint tint functions stay in the PDF, with no PF alternate.
    pub spots: Vec<Ink>,
    doc: Arc<Document>,
    objects: HashSet<ObjectId>,
    stream: Stream,
}

impl Pdf {
    // A selected page holds references to shared fonts and images. Copy the
    // reachable graph only while writing or separating this individual form.
    pub(crate) fn form(&self) -> Result<(Document, ObjectId), String> {
        let mut fragment = Document::new();
        for &id in &self.objects {
            let object = self
                .doc
                .objects
                .get(&id)
                .ok_or("broken PDF resource reference")?;
            fragment.objects.insert(id, object.clone());
            fragment.max_id = fragment.max_id.max(id.0);
        }
        let id = fragment
            .try_add_object(self.stream.clone())
            .map_err(error)?;
        fragment.trailer.set("Form", id);
        Ok((fragment, id))
    }

    pub(super) fn cost(&self) -> usize {
        self.stream.content.len() + self.objects.capacity() * size_of::<ObjectId>()
    }

    pub fn embed(&self, dst: &mut Document) -> Result<ObjectId, String> {
        let (mut fragment, _) = self.form()?;
        let count = fragment.objects.len() as u64;
        if u64::from(dst.max_id) + count >= u64::from(u32::MAX) {
            return Err("PDF object number out of range".into());
        }
        fragment.renumber_objects_with(dst.max_id + 1);
        let form = fragment
            .trailer
            .get(b"Form")
            .and_then(Object::as_reference)
            .map_err(error)?;
        dst.max_id = fragment.max_id;
        dst.objects.extend(fragment.objects);
        Ok(form)
    }
}

fn error(e: lopdf::Error) -> String {
    format!("could not parse PDF: {e}")
}

fn resolve<'a>(doc: &'a Document, obj: &'a Object) -> Result<&'a Object, String> {
    doc.dereference(obj).map(|(_, o)| o).map_err(error)
}

fn numbers<const N: usize>(doc: &Document, obj: &Object) -> Result<[f64; N], String> {
    let items = resolve(doc, obj)?.as_array().map_err(error)?;
    if items.len() != N {
        return Err(format!("expected {N} components in the PDF array"));
    }
    let mut result = [0.; N];
    for (out, item) in result.iter_mut().zip(items) {
        *out = resolve(doc, item)?.as_float_f64().map_err(error)?;
        if !out.is_finite() {
            return Err("non-finite number in PDF".into());
        }
    }
    Ok(result)
}

fn array<const N: usize>(values: [f64; N]) -> Object {
    Object::Array(values.into_iter().map(Object::Real).collect())
}

fn inherited<'a>(
    doc: &'a Document,
    mut page: &'a Dictionary,
    key: &[u8],
) -> Result<Option<&'a Object>, String> {
    for _ in 0..=256 {
        if let Ok(value) = page.get(key) {
            return resolve(doc, value).map(Some);
        }
        if !page.has(b"Parent") {
            return Ok(None);
        }
        page = page
            .get_deref(b"Parent", doc)
            .and_then(Object::as_dict)
            .map_err(error)?;
    }
    Err("cyclic or deeply nested PDF page tree".into())
}

fn geometry(
    doc: &Document,
    page: &Dictionary,
    form: &mut Dictionary,
    layout: Option<Point>,
) -> Result<PageBoxes, String> {
    let media = match layout {
        Some(_) => page.get(b"MediaBox").map_err(error)?,
        None => inherited(doc, page, b"MediaBox")?.ok_or("missing PDF MediaBox")?,
    };
    let [mut x, mut y, mut right, mut top] = numbers(doc, media)?;
    // A crop or UserUnit could conceal a worker page with the wrong raw size.
    if let Some((w, h)) = layout {
        for (span, expected) in [(right - x, w), (top - y, h)] {
            if expected <= 0 || (span * 25_400_000. / 72. - expected as f64).abs() > 2_000. {
                return Err("PDF MediaBox differs from the reported layout metrics".into());
            }
        }
    }
    if let Some(crop) = inherited(doc, page, b"CropBox")? {
        let [a, b, c, d] = numbers(doc, crop)?;
        x = x.max(a);
        y = y.max(b);
        right = right.min(c);
        top = top.min(d);
    }
    if right <= x || top <= y {
        return Err("PDF page boxes have no common area".into());
    }
    let visible = [x, y, right, top];
    let clipped = |key: &[u8]| -> Result<[f64; 4], String> {
        let Ok(value) = page.get(key) else {
            return Ok(visible);
        };
        let [a, b, c, d] = numbers(doc, value)?;
        let area = [a.max(x), b.max(y), c.min(right), d.min(top)];
        if area[2] <= area[0] || area[3] <= area[1] {
            return Err("PDF page boxes have no common area".into());
        }
        Ok(area)
    };
    let bleed = clipped(b"BleedBox")?;
    let [x, y, right, top] = clipped(b"TrimBox")?;
    if bleed[0] > x || bleed[1] > y || bleed[2] < right || bleed[3] < top {
        return Err("PDF BleedBox must contain the TrimBox".into());
    }
    let unit = if page.has(b"UserUnit") {
        page.get_deref(b"UserUnit", doc)
            .and_then(Object::as_float_f64)
            .map_err(error)?
    } else {
        1.
    };
    if !(unit > 0. && unit <= 75_000.) {
        return Err("invalid PDF UserUnit".into());
    }
    let rotation = inherited(doc, page, b"Rotate")?
        .map(Object::as_i64)
        .transpose()
        .map_err(error)?
        .unwrap_or(0)
        .rem_euclid(360);
    // PDF Rotate is clockwise. Keep the page's native clipping rectangle
    // and transform both it and the artwork through the same matrix.
    let matrix = match rotation {
        0 => [1., 0., 0., 1., -x, -y],
        90 => [0., -1., 1., 0., -y, right],
        180 => [-1., 0., 0., -1., right, top],
        270 => [0., 1., -1., 0., top, -x],
        _ => return Err("PDF Rotate must be a multiple of 90 degrees".into()),
    };
    form.set("BBox", array(visible));
    form.set("Matrix", array(matrix.map(|v| v * unit * 25.4 / 72.)));
    let nm = |v: f64| {
        let value = (v * unit * 25_400_000. / 72.).round_ties_even();
        if !value.is_finite() || value.abs() >= -(i64::MIN as f64) {
            return Err("PDF dimensions out of range in nanometers");
        }
        Ok(value as i64)
    };
    let (w, h) = (nm(right - x)?, nm(top - y)?);
    if w <= 0 || h <= 0 {
        return Err("PDF dimensions must be positive".into());
    }
    let measured = if rotation % 180 == 0 { (w, h) } else { (h, w) };
    if let Some((w, h)) = layout
        && (w.abs_diff(measured.0) > 2_000 || h.abs_diff(measured.1) > 2_000)
    {
        return Err("effective page box differs from the Typst layout dimensions".into());
    }
    if let Some(layout) = layout {
        return Ok(PageBoxes::plain(layout));
    }
    let rect = |[x, y, r, t]: [f64; 4]| -> Result<(Point, Point), String> {
        let (a, b) = super::point(matrix, (x, y));
        let (c, d) = super::point(matrix, (r, t));
        Ok((
            (nm(a.min(c))?, nm(b.min(d))?),
            (nm(a.max(c))?, nm(b.max(d))?),
        ))
    };
    Ok(PageBoxes {
        size: measured,
        bounds: rect(visible)?,
        bleed: rect(bleed)?,
    })
}

fn contents(doc: &Document, page: &Dictionary) -> Result<Vec<u8>, String> {
    let Ok(value) = page.get(b"Contents") else {
        return Ok(Vec::new());
    };
    let streams = match resolve(doc, value)? {
        Object::Array(parts) => parts.as_slice(),
        Object::Null => return Ok(Vec::new()),
        one => std::slice::from_ref(one),
    };
    let mut content = Vec::new();
    for part in streams {
        let stream = resolve(doc, part)?.as_stream().map_err(error)?;
        // Never fall back to writing still-compressed bytes as PDF operators.
        if stream.dict.has(b"Filter") {
            stream.filters().map_err(error)?;
        }
        let bytes = stream
            .get_plain_content_with_limit(LIMIT - content.len())
            .map_err(error)?;
        if bytes.len() >= LIMIT - content.len() {
            return Err("decompressed PDF page content exceeds the size limit".into());
        }
        content.extend_from_slice(&bytes);
        content.push(b'\n');
    }
    Ok(content)
}

/// Reuse the importer’s graph and font checks after production assembly.
/// OCGs belong to the enclosing job, not to the imported graphics.
pub(crate) fn inspect_page(doc: &Document, page: &Dictionary) -> Result<(), String> {
    let scope = page
        .get_deref(b"Resources", doc)
        .and_then(Object::as_dict)
        .map_err(error)?;
    let mut form = dictionary! { "Resources" => scope.clone() };
    if let Ok(group) = page.get(b"Group") {
        form.set("Group", group.clone());
    }
    resources::inspect(doc, &form, scope, &contents(doc, page)?)?;
    Ok(())
}

impl Source {
    pub(crate) fn load(bytes: &[u8]) -> Result<Self, String> {
        let options = LoadOptions {
            strict: true,
            max_decompressed_size: Some(LIMIT),
            ..Default::default()
        };
        let doc = Document::load_mem_with_options(bytes, options).map_err(error)?;
        resources::passive(&doc)?;
        let pages: Vec<_> = doc.page_iter().take(32_769).collect();
        if pages.is_empty() || pages.len() > 32_768 {
            return Err("expected a PDF with 1 to 32768 pages".into());
        }
        Ok(Self {
            doc: Arc::new(doc),
            pages: pages.into(),
        })
    }

    /// Typst outlines and cross-references paint their text in the content
    /// stream. Their link rectangles have no role on the printed sheet.
    #[cfg(feature = "typeset")]
    pub(crate) fn typeset(bytes: &[u8]) -> Result<Self, String> {
        let mut source = Self::load(bytes)?;
        let doc = Arc::make_mut(&mut source.doc);
        for &id in source.pages.iter() {
            doc.get_dictionary_mut(id).map_err(error)?.remove(b"Annots");
        }
        Ok(source)
    }

    pub(crate) fn document(&self) -> &Document {
        &self.doc
    }
    pub(crate) fn len(&self) -> usize {
        self.pages.len()
    }
    fn dictionary(&self, n: NonZeroUsize) -> Result<&Dictionary, String> {
        let id = self
            .pages
            .get(n.get() - 1)
            .ok_or("PDF page number out of range or invalid page tree")?;
        let page = self.doc.get_dictionary(*id).map_err(error)?;
        if !page.has_type(b"Page") {
            return Err("invalid PDF page object".into());
        }
        Ok(page)
    }
    pub(super) fn boxes(&self, n: NonZeroUsize) -> Result<PageBoxes, String> {
        geometry(&self.doc, self.dictionary(n)?, &mut Dictionary::new(), None)
    }
    pub(crate) fn page(&self, n: NonZeroUsize, layout: Option<Point>) -> Result<Pdf, String> {
        let doc = self.document();
        let page = self.dictionary(n)?;
        if let Ok(annotations) = page.get(b"Annots")
            && !resolve(doc, annotations)?
                .as_array()
                .map_err(error)?
                .is_empty()
        {
            return Err("flatten PDF annotations into the page content before importing".into());
        }
        let mut form = dictionary! {"Type"=>"XObject", "Subtype"=>"Form"};
        let boxes = geometry(doc, page, &mut form, layout)?;
        let empty = Dictionary::new();
        let resources = inherited(doc, page, b"Resources")?
            .map(Object::as_dict)
            .transpose()
            .map_err(error)?
            .unwrap_or(&empty);
        form.set("Resources", resources.clone());
        if let Ok(group) = page.get(b"Group") {
            form.set("Group", group.clone());
        }
        let content = contents(doc, page)?;
        let (objects, spots) = resources::inspect(doc, &form, resources, &content)?;
        Ok(Pdf {
            boxes,
            spots,
            doc: self.doc.clone(),
            objects,
            stream: Stream::new(form, content),
        })
    }
}

#[cfg(any(test, feature = "typeset"))]
pub(super) fn single(bytes: &[u8], layout: Option<Point>) -> Result<Pdf, String> {
    let source = Source::load(bytes)?;
    if source.len() != 1 {
        return Err("expected a single page, got a multipage PDF".into());
    }
    source.page(NonZeroUsize::MIN, layout)
}
