//! ISO 15930-7:2010, generated production pages only. Assemble before
//! assigning the one printing condition and the document identity.
use super::{check_identifier, embed, read, verify};
use lopdf::{Dictionary, Document, Object, Stream, StringFormat, dictionary, text_string};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

mod resources;
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    format!("PDF/X-4: {e}")
}

fn metadata(title: &str, id: &[u8], date: OffsetDateTime) -> Result<(Dictionary, Vec<u8>)> {
    let producer = concat!("Printarium ", env!("CARGO_PKG_VERSION"));
    let iso = date
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(err)?;
    let stamp = text_string(&format!(
        "D:{}Z",
        iso.trim_end_matches('Z').replace(['-', ':', 'T'], "")
    ));
    let info = dictionary! {
        "Title"=>text_string(title), "Producer"=>text_string(producer), "Creator"=>text_string(producer),
        "Trapped"=>"False", "GTS_PDFXVersion"=>text_string("PDF/X-4"),
        "CreationDate"=>stamp.clone(), "ModDate"=>stamp,
    };
    let hex = id.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let uuid = format!(
        "uuid:{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    );
    let title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let xml = format!(
        r#"<?xpacket begin="{}" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/"
   xmlns:pdf="http://ns.adobe.com/pdf/1.3/" xmlns:xmp="http://ns.adobe.com/xap/1.0/"
   xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/" xmlns:pdfxid="http://www.npes.org/pdfx/ns/id/"
   pdfxid:GTS_PDFXVersion="PDF/X-4" pdf:Trapped="False" pdf:Producer="{producer}"
   xmp:CreatorTool="{producer}" xmp:CreateDate="{iso}" xmp:ModifyDate="{iso}" xmp:MetadataDate="{iso}"
   xmpMM:DocumentID="{uuid}" xmpMM:InstanceID="{uuid}" xmpMM:VersionID="1" xmpMM:RenditionClass="default">
   <dc:title><rdf:Alt><rdf:li xml:lang="x-default">{title}</rdf:li></rdf:Alt></dc:title>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#,
        '\u{feff}'
    );
    Ok((info, xml.into_bytes()))
}

fn layers(doc: &Document) -> Result<()> {
    let root = doc.catalog().map_err(err)?;
    let groups: std::collections::HashSet<_> = doc
        .objects
        .iter()
        .filter_map(|(id, obj)| {
            obj.as_dict()
                .is_ok_and(|d| d.has_type(b"OCG"))
                .then_some(*id)
        })
        .collect();
    if groups.is_empty() && !root.has(b"OCProperties") {
        return Ok(());
    }
    let props = root
        .get_deref(b"OCProperties", doc)
        .and_then(Object::as_dict)
        .map_err(err)?;
    let registered = props.get(b"OCGs").and_then(Object::as_array).map_err(err)?;
    let config = props
        .get_deref(b"D", doc)
        .and_then(Object::as_dict)
        .map_err(err)?;
    let ordered = config
        .get(b"Order")
        .and_then(Object::as_array)
        .map_err(err)?;
    let title = config
        .get(b"Name")
        .and_then(lopdf::decode_text_string)
        .map_err(err)?;
    let declared: std::collections::HashSet<_> = registered
        .iter()
        .map(Object::as_reference)
        .collect::<std::result::Result<_, _>>()
        .map_err(err)?;
    if title.trim().is_empty()
        || config.has(b"AS")
        || config.has(b"OFF")
        || props.has(b"Configs")
        || ordered != registered
        || groups != declared
        || groups.len() != registered.len()
        || groups.is_empty()
    {
        return Err(err(
            "expected one named configuration covering every production layer",
        ));
    }
    Ok(())
}

pub(crate) fn pdfx4(
    bytes: &[u8],
    profile: &[u8],
    identifier: &str,
    title: &str,
) -> Result<Vec<u8>> {
    check_identifier(identifier)?;
    if title.trim().is_empty() || title.chars().any(char::is_control) {
        return Err(err(
            "expected a nonempty document title without control characters",
        ));
    }
    let mut doc = read(bytes, profile)?;
    let root = doc.catalog().map_err(err)?;
    if root.has(b"OutputIntents")
        || root.has(b"Metadata")
        || doc.trailer.has(b"Prev")
        || doc.trailer.has(b"Info")
        || doc.max_id > u32::MAX - 8
    {
        return Err(err(
            "expected a newly assembled document without an output intent",
        ));
    }
    resources::profile_version(profile)?;
    doc.version = "1.6".into();
    resources::prepare(&mut doc)?;

    let epoch =
        std::env::var("SOURCE_DATE_EPOCH").unwrap_or_else(|_| env!("PRINTARIUM_EPOCH").into());
    let date = epoch
        .parse()
        .ok()
        .and_then(|v| OffsetDateTime::from_unix_timestamp(v).ok())
        .ok_or("invalid SOURCE_DATE_EPOCH")?;
    let mut hash = Sha256::new();
    for v in [
        bytes,
        profile,
        identifier.as_bytes(),
        title.as_bytes(),
        epoch.as_bytes(),
    ] {
        hash.update((v.len() as u64).to_be_bytes());
        hash.update(v);
    }
    let mut id = hash.finalize()[..16].to_vec();
    id[6] = (id[6] & 0x0f) | 0x80;
    id[8] = (id[8] & 0x3f) | 0x80;
    let (info, xmp) = metadata(title, &id, date)?;
    let ids = Object::Array(vec![Object::String(id, StringFormat::Hexadecimal); 2]);
    let info_ref = doc.add_object(info.clone());
    doc.trailer.set("ID", ids.clone());
    doc.trailer.set("Info", info_ref);
    let meta = doc.add_object(Stream::new(
        dictionary! {"Type"=>"Metadata","Subtype"=>"XML"},
        xmp.clone(),
    ));
    doc.catalog_mut().map_err(err)?.set("Metadata", meta);
    let intent = embed(&mut doc, profile, identifier)?;
    let condition = doc.get_dictionary(intent).map_err(err)?.clone();
    doc.prune_objects();
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(err)?;

    let doc = read(&out, profile)?;
    let stream = doc
        .catalog()
        .and_then(|d| d.get_deref(b"Metadata", &doc))
        .and_then(Object::as_stream)
        .map_err(err)?;
    if doc.version != "1.6"
        || doc.get_dictionary(intent).ok() != Some(&condition)
        || doc.trailer.get(b"ID").ok() != Some(&ids)
        || doc
            .trailer
            .get_deref(b"Info", &doc)
            .and_then(Object::as_dict)
            .ok()
            != Some(&info)
        || stream.dict.has(b"Filter")
        || stream.content != xmp
        || verify(&doc, profile)? != identifier
    {
        return Err(err(
            "document identity, metadata or output intent changed during serialization",
        ));
    }
    roxmltree::Document::parse(std::str::from_utf8(&stream.content).map_err(err)?).map_err(err)?;
    layers(&doc)?;
    resources::check(&doc)?;
    Ok(out)
}
