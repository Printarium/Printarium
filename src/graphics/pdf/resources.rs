use super::{Dictionary, Document, Ink, LIMIT, Object, ObjectId, error, resolve, spots};
use lopdf::content::Content;
use std::collections::HashSet;

/// Inspect dictionaries, including actions outside the page's rendering graph.
/// Do not search stream bytes or strings for names: text may contain "/JS".
pub(super) fn passive(doc: &Document) -> Result<(), String> {
    if doc.trailer.has(b"Encrypt") || doc.encryption_state.is_some() {
        return Err("encrypted PDFs are unsupported".into());
    }
    fn visit(doc: &Document, obj: &Object, depth: usize) -> Result<(), String> {
        if depth > 64 {
            return Err("PDF object nesting is too deep".into());
        }
        let dict = match obj {
            Object::Dictionary(d) => d,
            Object::Stream(s) => {
                if s.dict.has(b"F") || s.dict.has(b"Ref") || s.dict.has(b"OPI") {
                    return Err("PDF references an external file".into());
                }
                &s.dict
            }
            Object::Array(items) => {
                for item in items {
                    visit(doc, item, depth + 1)?;
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        let name = |key: &[u8]| dict.get_deref(key, doc).and_then(Object::as_name).ok();
        if matches!(
            name(b"Type"),
            Some(b"Action" | b"Filespec" | b"EmbeddedFile" | b"OCG" | b"OCMD")
        ) || matches!(
            name(b"Subtype"),
            Some(b"PS" | b"RichMedia" | b"Movie" | b"Sound" | b"3D" | b"FileAttachment")
        ) || matches!(
            name(b"S"),
            Some(
                b"JavaScript"
                    | b"Launch"
                    | b"GoTo"
                    | b"GoToR"
                    | b"GoToE"
                    | b"Named"
                    | b"Thread"
                    | b"Hide"
                    | b"ResetForm"
                    | b"SetOCGState"
                    | b"Trans"
                    | b"URI"
                    | b"SubmitForm"
                    | b"ImportData"
                    | b"Rendition"
                    | b"Movie"
                    | b"Sound"
                    | b"GoTo3DView"
            )
        ) || dict.iter().any(|(key, _)| {
            matches!(
                key.as_slice(),
                b"OpenAction"
                    | b"AA"
                    | b"JS"
                    | b"JavaScript"
                    | b"AcroForm"
                    | b"EmbeddedFiles"
                    | b"XFA"
                    | b"RichMediaContent"
                    | b"OCProperties"
            )
        }) {
            return Err(
                "PDF contains active content, file actions or unsupported optional layers".into(),
            );
        }
        for (_, value) in dict.iter() {
            visit(doc, value, depth + 1)?;
        }
        Ok(())
    }
    for obj in doc.objects.values() {
        visit(doc, obj, 0)?;
    }
    Ok(())
}

fn embedded<'a>(doc: &'a Document, mut font: &'a Dictionary) -> bool {
    let subtype = font
        .get_deref(b"Subtype", doc)
        .and_then(Object::as_name)
        .ok();
    if subtype == Some(b"Type3") {
        return font
            .get_deref(b"CharProcs", doc)
            .and_then(Object::as_dict)
            .is_ok_and(|d| !d.is_empty());
    }
    if subtype == Some(b"Type0") {
        let Ok(descendants) = font
            .get_deref(b"DescendantFonts", doc)
            .and_then(Object::as_array)
        else {
            return false;
        };
        let [cid] = descendants.as_slice() else {
            return false;
        };
        let Ok((_, Object::Dictionary(child))) = doc.dereference(cid) else {
            return false;
        };
        font = child;
    }
    let Ok(descriptor) = font
        .get_deref(b"FontDescriptor", doc)
        .and_then(Object::as_dict)
    else {
        return false;
    };
    [b"FontFile".as_slice(), b"FontFile2", b"FontFile3"]
        .iter()
        .any(|key| {
            descriptor
                .get_deref(key, doc)
                .and_then(Object::as_stream)
                .is_ok_and(|s| !s.content.is_empty())
        })
}

// Check font selection at its use site, not every font in a shared page tree.
fn fonts(doc: &Document, scope: &Dictionary, content: &[u8]) -> Result<(), String> {
    for op in Content::decode_iter(content) {
        let op = op.map_err(error)?;
        let kind = match op.operator.as_str() {
            "Tf" => b"Font".as_slice(),
            "gs" => b"ExtGState",
            "Do" => b"XObject",
            _ => continue,
        };
        let key = op
            .operands
            .first()
            .ok_or("missing PDF resource name")?
            .as_name()
            .map_err(error)?;
        let resource = scope
            .get_deref(kind, doc)
            .and_then(Object::as_dict)
            .and_then(|d| d.get_deref(key, doc))
            .map_err(error)?;
        if kind == b"XObject" {
            let stream = resource.as_stream().map_err(error)?;
            if !matches!(
                stream
                    .dict
                    .get_deref(b"Subtype", doc)
                    .and_then(Object::as_name),
                Ok(b"Form" | b"Image")
            ) {
                return Err("unsupported PDF XObject".into());
            }
            continue;
        }
        let mut font = resource.as_dict().map_err(error)?;
        if kind == b"ExtGState" {
            let Ok(value) = font.get(b"Font") else {
                continue;
            };
            let selection = resolve(doc, value)?.as_array().map_err(error)?;
            let item = selection
                .first()
                .ok_or("PDF graphics state is missing a font")?;
            font = resolve(doc, item)?.as_dict().map_err(error)?;
        }
        if !embedded(doc, font) {
            return Err(format!(
                "PDF font {} is not embedded",
                String::from_utf8_lossy(key)
            ));
        }
    }
    Ok(())
}

struct Graph<'a> {
    doc: &'a Document,
    page: &'a Dictionary,
    active: HashSet<ObjectId>,
    seen: HashSet<ObjectId>,
    spots: Vec<Ink>,
    remaining: usize,
}

impl Graph<'_> {
    fn drawing(&mut self, parent: &Dictionary, s: &lopdf::Stream) -> Result<(), String> {
        let scope = if parent.has(b"Resources") {
            parent
                .get_deref(b"Resources", self.doc)
                .and_then(Object::as_dict)
                .map_err(error)?
        } else {
            self.page
        };
        if s.dict.has(b"Filter") {
            s.filters().map_err(error)?;
        }
        let content = s
            .get_plain_content_with_limit(self.remaining)
            .map_err(error)?;
        self.remaining -= content.len();
        fonts(self.doc, scope, &content)
    }

    fn dictionary(&mut self, dict: &Dictionary, depth: usize) -> Result<(), String> {
        if matches!(
            dict.get_type(),
            Ok(b"Page" | b"Pages" | b"Catalog" | b"ObjStm" | b"XRef")
        ) {
            return Err("PDF resources reference the document structure".into());
        }
        // Type 3 glyphs are miniature PDF drawings with their own font scope.
        let doc = self.doc;
        if matches!(
            dict.get_deref(b"Subtype", doc).and_then(Object::as_name),
            Ok(b"Type3")
        ) {
            let procs = dict
                .get_deref(b"CharProcs", doc)
                .and_then(Object::as_dict)
                .map_err(error)?;
            for (_, glyph) in procs.iter() {
                self.drawing(dict, resolve(doc, glyph)?.as_stream().map_err(error)?)?;
            }
        }
        for (_, o) in dict.iter() {
            self.walk(o, depth + 1)?;
        }
        Ok(())
    }

    fn walk(&mut self, obj: &Object, depth: usize) -> Result<(), String> {
        if depth > 64 {
            return Err("PDF resource graph is too deep".into());
        }
        let doc = self.doc;
        match obj {
            Object::Reference(id) => {
                if self.seen.contains(id) {
                    return Ok(());
                }
                if !self.active.insert(*id) {
                    return Err("cyclic PDF resource reference".into());
                }
                let target = doc.objects.get(id).ok_or("broken PDF resource reference")?;
                self.walk(target, depth + 1)?;
                self.active.remove(id);
                self.seen.insert(*id);
            }
            Object::Array(items) => {
                spots::inspect(doc, items, &mut self.spots)?;
                for item in items {
                    self.walk(item, depth + 1)?;
                }
            }
            Object::Dictionary(d) => self.dictionary(d, depth)?,
            Object::Stream(s) => {
                let dict = &s.dict;
                if dict
                    .get_deref(b"Subtype", doc)
                    .and_then(Object::as_name)
                    .ok()
                    == Some(b"Form")
                    || dict
                        .get_deref(b"PatternType", doc)
                        .and_then(Object::as_i64)
                        .ok()
                        == Some(1)
                {
                    self.drawing(dict, s)?;
                }
                self.dictionary(dict, depth)?;
            }
            _ => (),
        }
        Ok(())
    }
}

pub(super) fn inspect(
    doc: &Document,
    form: &Dictionary,
    page: &Dictionary,
    content: &[u8],
) -> Result<(HashSet<ObjectId>, Vec<Ink>), String> {
    fonts(doc, page, content)?;
    let mut graph = Graph {
        doc,
        page,
        active: HashSet::new(),
        seen: HashSet::new(),
        spots: Vec::new(),
        remaining: LIMIT - content.len(),
    };
    graph.dictionary(form, 0)?;
    Ok((graph.seen, graph.spots))
}
