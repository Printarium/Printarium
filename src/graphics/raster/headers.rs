//! Check original container metadata before codecs expand palettes, convert
//! CMYK to RGB, ignore malformed profiles, or silently select a first frame.
use super::{Orientation, check_size};
use crate::icc::MAX_PROFILE;

fn orientation(exif: &[u8]) -> Result<(), String> {
    if Orientation::from_exif_chunk(exif).is_some_and(|o| o != Orientation::NoTransforms) {
        return Err("normalize the image to EXIF orientation 1 before importing".into());
    }
    Ok(())
}

pub(super) fn png(bytes: &[u8]) -> Result<(Option<&[u8]>, Vec<u8>), String> {
    let mut rest = &bytes[8..];
    let mut tag = None;
    let mut clean = bytes[..8].to_vec();
    while let Some(header) = rest.get(..8) {
        let n = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
        let chunk = rest
            .get(..12usize.saturating_add(n))
            .ok_or("truncated PNG data")?;
        let payload = &chunk[8..8 + n];
        rest = &rest[chunk.len()..];
        // sRGB must occur before PLTE and IDAT. Never retain text, timestamps,
        // EXIF, private chunks or unrelated color hints for inline SVG data.
        if matches!(&header[4..], b"IHDR" | b"PLTE" | b"tRNS" | b"sRGB")
            || (tag == Some(&b"sRGB"[..]) && matches!(&header[4..], b"IDAT" | b"IEND"))
        {
            clean.extend_from_slice(chunk);
        }
        match &header[4..] {
            b"IHDR" if n == 13 => {
                let w = u32::from_be_bytes(payload[..4].try_into().unwrap());
                let h = u32::from_be_bytes(payload[4..8].try_into().unwrap());
                check_size((w, h), 1)?;
            }
            b"acTL" | b"fcTL" | b"fdAT" => return Err("animated PNG is unsupported".into()),
            b"eXIf" => orientation(payload)?,
            b"iCCP" | b"sRGB" => {
                if tag.replace(&header[4..]).is_some() {
                    return Err("conflicting or duplicate PNG ICC and sRGB tags".into());
                }
            }
            b"cICP" | b"mDCV" | b"cLLI" => {
                return Err("unsupported PNG CICP or HDR metadata".into());
            }
            b"IEND" if rest.is_empty() => return Ok((tag, clean)),
            b"IEND" => return Err("unexpected data after PNG end marker".into()),
            _ => (),
        }
    }
    Err("missing PNG end marker".into())
}

pub(super) fn jpeg(bytes: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let mut chunks: Vec<Option<&[u8]>> = Vec::new();
    let mut total = 0;
    let mut frame = false;
    let mut scan = false;
    let mut rest = &bytes[2..];
    loop {
        if scan {
            let index = rest
                .iter()
                .position(|&v| v == 0xff)
                .ok_or("missing JPEG end marker")?;
            rest = &rest[index..];
        }
        rest = rest.strip_prefix(&[0xff]).ok_or("invalid JPEG marker")?;
        while rest.first() == Some(&0xff) {
            rest = &rest[1..]
        }
        let (&marker, tail) = rest.split_first().ok_or("truncated JPEG marker")?;
        rest = tail;
        match marker {
            0 | 0xd0..=0xd7 if scan => continue,
            0xd9 if frame && rest.is_empty() => break,
            0xd8 | 0xd9 => return Err("multiple JPEG frames or invalid end marker".into()),
            _ => (),
        }
        let len = rest.get(..2).ok_or("truncated JPEG segment length")?;
        let n = u16::from_be_bytes([len[0], len[1]]) as usize;
        let data = rest.get(2..n).ok_or("truncated JPEG segment")?;
        rest = &rest[n..];
        match marker {
            0xc0..=0xc2 => {
                if frame || data.len() < 6 || data[0] != 8 || !matches!(data[5], 1 | 3) {
                    return Err(
                        "JPEG requires one 8-bit grayscale or RGB frame. CMYK is unsupported"
                            .into(),
                    );
                }
                let h = u16::from_be_bytes([data[1], data[2]]);
                let w = u16::from_be_bytes([data[3], data[4]]);
                check_size((w.into(), h.into()), data[5] as usize)?;
                frame = true;
            }
            0xe1 if data.starts_with(b"Exif\0\0") => orientation(&data[6..])?,
            0xe2 if data.starts_with(b"MPF\0") => {
                return Err("multi-image JPEG is unsupported".into());
            }
            0xe2 if data.starts_with(b"ICC_PROFILE\0") => {
                let [index, count, payload @ ..] = &data[12..] else {
                    return Err("truncated JPEG ICC segment".into());
                };
                if chunks.is_empty() {
                    chunks.resize(*count as usize, None)
                }
                total += payload.len();
                if *index == 0
                    || *index > *count
                    || *count as usize != chunks.len()
                    || total > MAX_PROFILE
                    || chunks[*index as usize - 1].replace(payload).is_some()
                {
                    return Err(
                        "invalid or duplicate JPEG ICC segment, or profile exceeds 8 MiB".into(),
                    );
                }
            }
            _ => (),
        }
        scan = marker == 0xda;
    }
    if chunks.is_empty() {
        return Ok(None);
    }
    let mut icc = Vec::with_capacity(total);
    for chunk in chunks {
        icc.extend_from_slice(chunk.ok_or("missing JPEG ICC segment")?);
    }
    Ok(Some(icc))
}
