//! Attach and read back an embedded output condition. PDF/X-4 applies
//! additional constraints to complete, assembled production documents.
use lopdf::{Document, LoadOptions, Object, Stream, decode_text_string, dictionary, text_string};
use sha2::{Digest, Sha256};

mod pdfx4;
pub(crate) use pdfx4::pdfx4;

fn read(bytes: &[u8], expected: &[u8]) -> Result<Document, String> {
    if expected.is_empty() || expected.len() > crate::icc::MAX_PROFILE {
        return Err("destination ICC profile is empty or larger than 8 MiB".into());
    }
    let doc = Document::load_mem_with_options(
        bytes,
        LoadOptions {
            strict: true,
            max_decompressed_size: Some(32 * 1024 * 1024),
            ..Default::default()
        },
    )
    .map_err(|e| format!("cannot read PDF output intent: {e}"))?;
    if doc.was_encrypted() || doc.trailer.has(b"Encrypt") {
        return Err("cannot verify the output intent of an encrypted PDF".into());
    }
    Ok(doc)
}

pub(crate) fn check_identifier(id: &str) -> Result<(), String> {
    if id.trim().is_empty() || id.chars().any(char::is_control) || id.len() > 1024 {
        return Err(
            "OutputConditionIdentifier is empty, contains control characters or exceeds 1024 bytes"
                .into(),
        );
    }
    Ok(())
}

fn embed(doc: &mut Document, expected: &[u8], identifier: &str) -> Result<lopdf::ObjectId, String> {
    let profile = doc.add_object(Stream::new(dictionary! {"N"=>4}, expected.to_vec()));
    let intent = doc.add_object(dictionary! {
        "Type"=>"OutputIntent","S"=>"GTS_PDFX",
        "OutputConditionIdentifier"=>text_string(identifier),
        "OutputCondition"=>text_string(identifier),
        "Info"=>text_string(&format!("{identifier} / CMYK / ICC SHA-256 {:x}", Sha256::digest(expected))),
        "DestOutputProfile"=>profile,
    });
    doc.catalog_mut()
        .map_err(|e| e.to_string())?
        .set("OutputIntents", vec![intent.into()]);
    Ok(intent)
}

/// Check the catalog's unique GTS_PDFX intent against the exact job profile.
/// The identifier must be present. Its press meaning requires separate evidence.
pub fn inspect(bytes: &[u8], expected: &[u8]) -> Result<(), String> {
    let doc = read(bytes, expected)?;
    verify(&doc, expected).map(|_| ())
}

fn verify(doc: &Document, expected: &[u8]) -> Result<String, String> {
    let intents = doc
        .catalog()
        .and_then(|c| c.get_deref(b"OutputIntents", doc))
        .and_then(Object::as_array)
        .map_err(|_| "missing or invalid PDF OutputIntents")?;
    let mut target = None;
    for item in intents {
        let intent = doc
            .dereference(item)
            .and_then(|(_, o)| o.as_dict())
            .map_err(|_| "expected an output intent dictionary")?;
        let kind = intent
            .get_deref(b"S", doc)
            .and_then(Object::as_name)
            .map_err(|_| "missing or invalid S entry in output intent")?;
        if kind == b"GTS_PDFX" && target.replace(intent).is_some() {
            return Err("duplicate GTS_PDFX output intent".into());
        }
    }
    let intent = target.ok_or("missing GTS_PDFX output intent")?;
    let identifier = intent
        .get_deref(b"OutputConditionIdentifier", doc)
        .and_then(decode_text_string)
        .map_err(|_| "missing or invalid OutputConditionIdentifier in output intent")?;
    check_identifier(&identifier)?;
    let stream = intent
        .get_deref(b"DestOutputProfile", doc)
        .and_then(Object::as_stream)
        .map_err(|_| "missing embedded DestOutputProfile in output intent")?;
    if intent.has(b"DestOutputProfileRef") || stream.dict.has(b"F") {
        return Err("output intent references both an embedded and an external profile".into());
    }
    if stream
        .dict
        .get_deref(b"N", doc)
        .and_then(Object::as_i64)
        .ok()
        != Some(4)
    {
        return Err("DestOutputProfile must declare four channels".into());
    }
    let profile = stream
        .get_plain_content_with_limit(crate::icc::MAX_PROFILE)
        .map_err(|e| format!("cannot decode output ICC profile: {e}"))?;
    if Sha256::digest(&profile) != Sha256::digest(expected) {
        return Err("embedded ICC profile SHA-256 differs from the destination profile".into());
    }
    if crate::icc::parse(&profile)?.space() != "CMYK" {
        return Err("output intent requires a CMYK output profile".into());
    }
    Ok(identifier)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{artwork, eval, icc::fixtures, loader};
    use std::path::Path;

    // Create only an in-memory catalog and a blank page. No compliance claims.
    fn pdf(icc: &[u8], channels: i64, identifier: &str, count: usize) -> Vec<u8> {
        let mut doc = Document::with_version("1.6");
        let mut stream = Stream::new(dictionary! {"N"=>channels}, icc.to_vec());
        stream.compress().unwrap();
        let profile = doc.add_object(stream);
        let intent = doc.add_object(dictionary! {
            "Type"=>"OutputIntent","S"=>"GTS_PDFX",
            "OutputConditionIdentifier"=>Object::string_literal(identifier),
            "DestOutputProfile"=>profile,
        });
        let pages = doc.new_object_id();
        let page=doc.add_object(dictionary!{"Type"=>"Page","Parent"=>pages,"MediaBox"=>vec![0.into(),0.into(),72.into(),72.into()]});
        doc.set_object(
            pages,
            dictionary! {"Type"=>"Pages","Kids"=>vec![page.into()],"Count"=>1},
        );
        let root=doc.add_object(dictionary!{"Type"=>"Catalog","Pages"=>pages,"OutputIntents"=>vec![intent.into();count]});
        doc.trailer.set("Root", root);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn compares_the_entire_embedded_profile() {
        let target = fixtures::black_only_cmyk().encode().unwrap();
        let bytes = pdf(&target, 4, "Synthetic K", 1);
        inspect(&bytes, &target).unwrap();
        let mut other = target.clone();
        *other.last_mut().unwrap() ^= 1;
        assert!(inspect(&bytes, &other).unwrap_err().contains("SHA-256"));
        assert!(inspect(&bytes, &[]).is_err());
    }

    #[test]
    fn rejects_missing_duplicate_or_unidentified_conditions() {
        let target = fixtures::black_only_cmyk().encode().unwrap();
        for (name, count) in [("Synthetic K", 0), ("Synthetic K", 2), ("  ", 1)] {
            assert!(inspect(&pdf(&target, 4, name, count), &target).is_err());
        }
    }

    #[test]
    fn verifies_channel_count_profile_class_and_validity_even_when_bytes_match() {
        let target = fixtures::black_only_cmyk().encode().unwrap();
        assert!(inspect(&pdf(&target, 3, "Wrong N", 1), &target).is_err());
        let rgb = fixtures::narrow_rgb().encode().unwrap();
        assert!(
            inspect(&pdf(&rgb, 4, "Wrong space", 1), &rgb)
                .unwrap_err()
                .contains("CMYK")
        );
        assert!(inspect(&pdf(b"invalid", 4, "Broken", 1), b"invalid").is_err());
    }

    fn sheet(target: artwork::Target) -> Vec<u8> {
        let p = loader::load(
            Path::new("tests/fixtures/tag/tag.pf"),
            Some(Path::new("tests/fixtures")),
        )
        .unwrap();
        let mut job = eval::prepare(&p).unwrap();
        artwork::build(
            crate::ir::DesignView {
                parts: &job.design,
                groups: &job.groups,
            },
            &mut job.resources,
            target,
        )
        .unwrap()
        .0
        .into_iter()
        .find(|(name, _)| name == "part-1-front.pdf")
        .unwrap()
        .1
    }

    #[test]
    fn pdfx4_seals_one_condition_and_preserves_the_page() {
        let target = fixtures::exchange_profile();
        let original = sheet(artwork::Target::Artwork);
        let identifier = "Synthetic print condition (K)";
        let candidate = pdfx4(&original, &target, identifier, "Tag").unwrap();
        let before = Document::load_mem(&original).unwrap();
        let after = Document::load_mem(&candidate).unwrap();
        assert!(!before.catalog().unwrap().has(b"OutputIntents"));
        assert_eq!(before.get_pages(), after.get_pages());
        let page = before.get_pages()[&1];
        assert_eq!(
            before.get_dictionary(page).unwrap(),
            after.get_dictionary(page).unwrap()
        );
        // PDF/X may normalize source ICC profiles. Preserve all drawing commands.
        assert_eq!(before.get_page_content(page), after.get_page_content(page));
        assert_eq!(verify(&after, &target).unwrap(), identifier);
        assert!(
            pdfx4(&candidate, &target, "Replacement", "Tag")
                .unwrap_err()
                .contains("without an output intent")
        );
    }

    #[test]
    fn pdfx4_rejects_ineligible_documents_identifiers_and_profiles() {
        let target = fixtures::exchange_profile();
        let original = sheet(artwork::Target::Artwork);
        for id in ["", "  ", "K\0test", "a\nb", &"x".repeat(1025)] {
            assert!(pdfx4(&original, &target, id, "Tag").is_err());
        }
        let rgb = fixtures::narrow_rgb().encode().unwrap();
        for profile in [b"".as_slice(), b"invalid", &rgb] {
            assert!(pdfx4(&original, profile, "K", "Tag").is_err());
        }
        for bytes in [
            sheet(artwork::Target::Proof),
            pdf(&target, 4, "K", 0),
            b"invalid".to_vec(),
        ] {
            assert!(pdfx4(&bytes, &target, "K", "Tag").is_err());
        }
    }
}
