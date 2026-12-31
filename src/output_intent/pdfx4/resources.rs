//! Production subset of ISO 15930-7, clauses 6.4–6.8 and 6.12–6.24.
use super::{Dictionary, Document, Object, Result, err};
use crate::{graphics, ir::PROCESS};
use lopdf::content::Content;
use std::collections::HashMap;

pub(super) fn profile_version(bytes: &[u8]) -> Result<()> {
    if !crate::icc::has_header(bytes) {
        return Err(err("invalid ICC header or profile length"));
    }
    if !matches!(bytes.get(8..10), Some([2, 0..=0x4f] | [4, 0..=0x2f])) {
        return Err(err("expected an ICC v2 or v4 through 4.2 profile"));
    }
    Ok(())
}

type Spots = HashMap<Vec<u8>, Vec<Object>>;

// Typst may supply a different sRGB matrix profile and an explicit Range
// on a PF spot. Only coalesce a verified linear tint of the same colour.
fn register(doc: &Document, parts: &[Object], spots: &mut Spots, strict: bool) -> Result<()> {
    let [_, name, space, function] = parts else {
        return Err(err("incomplete Separation"));
    };
    let name = name.as_name().map_err(err)?;
    let prior = spots.entry(name.to_vec()).or_insert_with(|| parts.to_vec());
    if prior == parts {
        return Ok(());
    }
    let alternate = graphics::pdf::linear(doc, space, function);
    if strict
        || alternate.is_none()
        || alternate != graphics::pdf::linear(doc, &prior[2], &prior[3])
    {
        return Err(err(format!(
            "conflicting alternate or tint for {}",
            String::from_utf8_lossy(name)
        )));
    }
    Ok(())
}

fn rewrite(obj: &mut Object, spots: &Spots) {
    let dict = match obj {
        Object::Dictionary(d) => d,
        Object::Stream(s) => &mut s.dict,
        Object::Array(items) => {
            if let [Object::Name(kind), Object::Name(name), ..] = &items[..]
                && kind == b"Separation"
                && let Some(def) = spots.get(name)
            {
                items.clone_from(def);
            } else {
                for item in items {
                    rewrite(item, spots);
                }
            }
            return;
        }
        _ => return,
    };
    for (_, value) in dict.iter_mut() {
        rewrite(value, spots);
    }
}

pub(super) fn prepare(doc: &mut Document) -> Result<()> {
    doc.prune_objects();
    for gray in [false, true] {
        let original = graphics::standard_profile(gray, false)?;
        let profile = graphics::standard_profile(gray, true)?;
        for obj in doc.objects.values_mut() {
            if let Object::Stream(stream) = obj
                && stream.dict.has(b"N")
                && stream.content == original
            {
                stream.set_plain_content(profile.clone());
            }
        }
    }
    let spots = scan(doc, false)?;
    if !spots.is_empty() {
        for obj in doc.objects.values_mut() {
            rewrite(obj, &spots);
        }
    }
    Ok(())
}

fn resolve<'a>(doc: &'a Document, obj: &'a Object) -> Result<&'a Object> {
    doc.dereference(obj).map(|(_, v)| v).map_err(err)
}

fn colors(doc: &Document, items: &[Object], spots: &mut Spots, strict: bool) -> Result<()> {
    let Some(Object::Name(kind)) = items.first() else {
        return Ok(());
    };
    match kind.as_slice() {
        b"Separation" => register(doc, items, spots, strict)?,
        b"ICCBased" if strict => {
            let [_, profile] = items else {
                return Err(err("incomplete ICCBased space"));
            };
            let stream = resolve(doc, profile)?.as_stream().map_err(err)?;
            let n = stream
                .dict
                .get_deref(b"N", doc)
                .and_then(Object::as_i64)
                .map_err(err)?;
            let raw = stream
                .get_plain_content_with_limit(crate::icc::MAX_PROFILE)
                .map_err(err)?;
            profile_version(&raw)?;
            let icc = moxcms::ColorProfile::new_from_slice(&raw).map_err(err)?;
            use moxcms::{DataColorSpace::*, ProfileClass::*};
            let transforms =
                icc.lut_a_to_b_perceptual.is_some() || icc.lut_a_to_b_colorimetric.is_some();
            if !matches!((n, icc.color_space), (3, Rgb) | (1, Gray))
                || !matches!(icc.pcs, Xyz | Lab)
                || !(transforms || icc.is_matrix_shaper() || n == 1 && icc.gray_trc.is_some())
                || !matches!(
                    icc.profile_class,
                    DisplayDevice | InputDevice | OutputDevice
                )
            {
                return Err(err(
                    "unsupported ICCBased profile class, channel count or space",
                ));
            }
        }
        b"DeviceN" => {
            let [_, names, _, _, tail @ ..] = items else {
                return Err(err("incomplete DeviceN"));
            };
            for ink in resolve(doc, names)?.as_array().map_err(err)? {
                let name = resolve(doc, ink)?.as_name().map_err(err)?;
                if PROCESS.iter().any(|v| v.as_bytes() == name) {
                    continue;
                }
                let alt = tail
                    .first()
                    .and_then(|a| resolve(doc, a).ok())
                    .and_then(|v| v.as_dict().ok())
                    .and_then(|d| {
                        d.get_deref(b"Colorants", doc)
                            .and_then(Object::as_dict)
                            .ok()
                    })
                    .and_then(|d| d.get_deref(name, doc).and_then(Object::as_array).ok());
                if !matches!(alt.map(Vec::as_slice), Some([Object::Name(k), Object::Name(n), _, _]) if k == b"Separation" && n == name)
                {
                    return Err(err("DeviceN spot requires a matching Colorants entry"));
                }
            }
        }
        _ => (),
    }
    Ok(())
}

fn intent(name: &[u8]) -> Result<()> {
    if matches!(
        name,
        b"RelativeColorimetric" | b"AbsoluteColorimetric" | b"Perceptual" | b"Saturation"
    ) {
        Ok(())
    } else {
        Err(err("invalid rendering intent"))
    }
}

fn content(data: &[u8]) -> Result<()> {
    for op in Content::decode_iter(data) {
        let op = op.map_err(err)?;
        let name = || {
            op.operands
                .first()
                .and_then(|v| v.as_name().ok())
                .unwrap_or_default()
        };
        match op.operator.as_str() {
            "rg" | "RG" => return Err(err("untagged DeviceRGB paint requires a source profile")),
            "cs" | "CS" if name() == b"DeviceRGB" => return Err(err("untagged DeviceRGB")),
            "ri" => intent(name())?,
            op if PDF_OPS.split_ascii_whitespace().any(|known| known == op) => (),
            op => return Err(err(format!("unsupported PDF operator {op}"))),
        }
    }
    Ok(())
}

const PDF_OPS: &str = r#"q Q cm w J j M d i gs m l c v y h re S s f F f* B B* b b* n W W*
BT ET Tc Tw Tz TL Tf Tr Ts Td TD Tm T* Tj TJ ' " CS cs SC SCN sc scn G g K k sh Do
MP DP BMC BDC EMC"#;

fn walk(doc: &Document, obj: &Object, spots: &mut Spots, strict: bool, depth: usize) -> Result<()> {
    if depth > 64 {
        return Err(err("object nesting exceeds 64 levels"));
    }
    let d = match obj {
        Object::Dictionary(d) => d,
        Object::Stream(s) => {
            if s.dict.has(b"F")
                || s.dict.has(b"OPI")
                || s.dict.has(b"Ref")
                || s.dict.has(b"Subtype2")
            {
                return Err(err("external or PostScript stream"));
            }
            if s.dict.has(b"Filter")
                && s.filters().map_err(err)?.iter().any(|f| {
                    !matches!(
                        *f,
                        b"FlateDecode"
                            | b"DCTDecode"
                            | b"ASCII85Decode"
                            | b"ASCIIHexDecode"
                            | b"RunLengthDecode"
                            | b"CCITTFaxDecode"
                    )
                })
            {
                return Err(err("unsupported stream filter"));
            }
            if strict
                && (s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Form")
                    || s.dict.has(b"PatternType"))
            {
                content(
                    &s.get_plain_content_with_limit(32 * 1024 * 1024)
                        .map_err(err)?,
                )?;
            }
            &s.dict
        }
        Object::Array(items) => {
            colors(doc, items, spots, strict)?;
            for item in items {
                walk(doc, item, spots, strict, depth + 1)?;
            }
            return Ok(());
        }
        Object::Name(v) if v == b"DeviceRGB" => {
            return Err(err("untagged DeviceRGB requires a source profile"));
        }
        _ => return Ok(()),
    };
    let name = |key: &[u8]| d.get_deref(key, doc).and_then(Object::as_name).ok();
    if matches!(
        name(b"Type"),
        Some(b"Action" | b"Filespec" | b"EmbeddedFile" | b"Annot" | b"OCMD")
    ) || matches!(name(b"Subtype"), Some(b"PS" | b"RichMedia" | b"Type3"))
        || matches!(
            name(b"S"),
            Some(b"JavaScript" | b"Launch" | b"URI" | b"GoTo" | b"GoToR")
        )
    {
        return Err(err("unsupported font, active content or external file"));
    }
    if let Some(v) = name(b"RI") {
        intent(v)?;
    }
    if name(b"Subtype") == Some(b"Image")
        && let Some(v) = name(b"Intent")
    {
        intent(v)?;
    }
    if d.has(b"TR2") && name(b"TR2") != Some(b"Default") {
        return Err(err("non-default transfer function"));
    }
    // An omitted page blending space inherits the CMYK printing condition.
    if name(b"S") == Some(b"Transparency") && d.has(b"CS") {
        let space = d.get_deref(b"CS", doc).map_err(err)?;
        let kind = space
            .as_array()
            .ok()
            .and_then(|a| a.first())
            .unwrap_or(space);
        if !matches!(
            kind.as_name().map_err(err)?,
            b"DeviceCMYK" | b"DeviceGray" | b"ICCBased" | b"CalGray" | b"CalRGB"
        ) {
            return Err(err("unsupported transparency blending colour space"));
        }
    }
    if d.has(b"BM")
        && !matches!(
            name(b"BM").ok_or("expected a single PDF blend mode")?,
            b"Normal"
                | b"Multiply"
                | b"Screen"
                | b"Overlay"
                | b"Darken"
                | b"Lighten"
                | b"ColorDodge"
                | b"ColorBurn"
                | b"HardLight"
                | b"SoftLight"
                | b"Difference"
                | b"Exclusion"
                | b"Hue"
                | b"Saturation"
                | b"Color"
                | b"Luminosity"
        )
    {
        return Err(err("unsupported blend mode"));
    }
    for (key, value) in d.iter() {
        match key.as_slice() {
            b"Alternate" if d.has(b"N") => continue, // ICCBased always uses the profile
            b"OpenAction"
            | b"AA"
            | b"JS"
            | b"JavaScript"
            | b"AcroForm"
            | b"EmbeddedFiles"
            | b"Annots"
            | b"PresSteps"
            | b"AlternatePresentations"
            | b"Alternates"
            | b"HT"
            | b"HTP"
            | b"TR"
            | b"OPI"
            | b"MixingHints" => {
                return Err(err(format!(
                    "unsupported /{}",
                    String::from_utf8_lossy(key)
                )));
            }
            _ => walk(doc, value, spots, strict, depth + 1)?,
        }
    }
    Ok(())
}

fn scan(doc: &Document, strict: bool) -> Result<Spots> {
    let mut spots = HashMap::new();
    for obj in doc.objects.values() {
        walk(doc, obj, &mut spots, strict, 0)?;
    }
    Ok(spots)
}

fn bounds(page: &Dictionary, key: &[u8]) -> Result<[f64; 4]> {
    let mut r = [0.; 4];
    let v = page.get(key).and_then(Object::as_array).map_err(err)?;
    for (out, value) in r.iter_mut().zip(v) {
        *out = value.as_float_f64().map_err(err)?;
    }
    if v.len() != 4 || r[2] <= r[0] || r[3] <= r[1] || !r.iter().all(|n| n.is_finite()) {
        return Err(err("invalid page rectangle"));
    }
    Ok(r)
}

pub(super) fn check(doc: &Document) -> Result<()> {
    let pages = doc.get_pages();
    if pages.is_empty() {
        return Err(err("empty document"));
    }
    for (_, id) in pages {
        let page = doc.get_dictionary(id).map_err(err)?;
        if page.has(b"ArtBox") {
            return Err(err("expected TrimBox without ArtBox"));
        }
        let mut outer = bounds(page, b"MediaBox")?;
        for key in [b"CropBox".as_slice(), b"BleedBox", b"TrimBox"] {
            if key != b"TrimBox" && !page.has(key) {
                continue;
            }
            let r = bounds(page, key)?;
            if r[0] < outer[0] || r[1] < outer[1] || r[2] > outer[2] || r[3] > outer[3] {
                return Err(err("page boxes are not nested"));
            }
            outer = r;
        }
        graphics::pdf::inspect_page(doc, page)?;
        content(&doc.get_page_content(id))?;
    }
    scan(doc, true).map(|_| ())
}
