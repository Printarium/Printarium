use super::*;
use image::{ExtendedColorType, ImageEncoder, codecs::jpeg::JpegEncoder};
use png::{BitDepth, ColorType, Info};
use std::borrow::Cow;

const SIZE: Option<Point> = Some((10_000_001, 12_000_001));
const ROTATED: &[u8] = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";

fn png_bytes(info: Info<'_>, samples: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let encoder = png::Encoder::with_info(&mut out, info).unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(samples).unwrap();
    writer.finish().unwrap();
    out
}

fn jpeg_bytes(rgb: bool, icc: Option<Vec<u8>>, rotate: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut out, 96);
    if let Some(profile) = icc {
        enc.set_icc_profile(profile).unwrap()
    }
    if rotate {
        enc.set_exif_metadata(ROTATED.to_vec()).unwrap()
    }
    if rgb {
        enc.encode(&[11, 45, 255, 144, 212, 15], 2, 1, ExtendedColorType::Rgb8)
    } else {
        enc.encode(&[55, 120], 2, 1, ExtendedColorType::L8)
    }
    .unwrap();
    out
}

fn stream(doc: &Document, id: ObjectId) -> &Stream {
    doc.get_object(id).unwrap().as_stream().unwrap()
}

fn embedded(r: &Raster) -> (Document, ObjectId) {
    let mut doc = Document::with_version("1.7");
    let id = r.embed(&mut doc).unwrap();
    let form = stream(&doc, id);
    let contents = std::str::from_utf8(&form.content).unwrap();
    assert!(contents.contains("10.000001 0 0 12.000001 0 0 cm"));
    let image_id = form
        .dict
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"XObject")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"Im")
        .unwrap()
        .as_reference()
        .unwrap();
    let image = stream(&doc, image_id);
    assert_eq!(image.get_plain_content().unwrap(), r.samples);
    if let Some(expected) = &r.icc {
        let space = image.dict.get(b"ColorSpace").unwrap().as_array().unwrap();
        assert_eq!(space[0].as_name().unwrap(), b"ICCBased");
        let profile = stream(&doc, space[1].as_reference().unwrap());
        assert_eq!(profile.get_plain_content().unwrap(), *expected);
        assert_eq!(
            profile.dict.get(b"N").unwrap().as_i64().unwrap(),
            r.channels as i64
        );
    }
    (doc, image_id)
}

#[test]
fn png_keeps_straight_sixteen_bit_samples_profile_and_soft_mask() {
    let mut info = Info::with_size(2, 2);
    info.color_type = ColorType::Rgba;
    info.bit_depth = BitDepth::Sixteen;
    let profile = ColorProfile::new_srgb().encode().unwrap();
    info.icc_profile = Some(Cow::Borrowed(&profile));
    let bytes = png_bytes(
        info,
        &[
            1, 2, 3, 4, 5, 6, 0, 0, 255, 255, 255, 255, 255, 255, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0,
        ],
    );
    let r = parse(&bytes, SIZE).unwrap();
    assert_eq!(r.icc.as_deref(), Some(profile.as_slice()));
    assert_eq!(r.pixels, (2, 2));
    assert_eq!(&r.rgba8()[..8], &[1, 3, 5, 0, 255, 255, 255, 0]);
    assert_eq!(
        r.ink_bounds(),
        Some(((5_000_000, 6_000_000), SIZE.unwrap()))
    );
    let (doc, id) = embedded(&r);
    let image = stream(&doc, id);
    let alpha = stream(
        &doc,
        image.dict.get(b"SMask").unwrap().as_reference().unwrap(),
    );
    assert_eq!(alpha.get_plain_content().unwrap(), [0, 0, 0, 1, 0, 0, 0, 0]);
    assert_eq!(
        image
            .dict
            .get(b"BitsPerComponent")
            .unwrap()
            .as_i64()
            .unwrap(),
        16
    );
    assert_eq!(
        &image.get_plain_content().unwrap()[..6],
        &[1, 2, 3, 4, 5, 6]
    );
}

#[test]
fn grey_png_distinguishes_unknown_source_from_explicit_srgb() {
    let mut info = Info::with_size(1, 1);
    info.color_type = ColorType::GrayscaleAlpha;
    let untagged = parse(&png_bytes(info.clone(), &[77, 0]), SIZE).unwrap();
    assert!(untagged.untagged());
    assert_eq!(untagged.rgba8(), [77, 77, 77, 0]);
    assert_eq!(untagged.ink_bounds(), None);
    let (doc, id) = embedded(&untagged);
    assert_eq!(
        stream(&doc, id)
            .dict
            .get(b"ColorSpace")
            .unwrap()
            .as_name()
            .unwrap(),
        b"DeviceGray"
    );
    info.srgb = Some(png::SrgbRenderingIntent::Perceptual);
    let tagged = parse(&png_bytes(info, &[255, 100]), SIZE).unwrap();
    assert!(tagged.srgb && !tagged.untagged());
    assert_eq!(tagged.rgba8(), [255, 255, 255, 100]);
    embedded(&tagged);
}

#[test]
fn generated_profiles_are_stable_and_embedded_profiles_are_untouched() {
    for gray in [true, false] {
        let bytes = crate::graphics::srgb_profile(gray).unwrap();
        let stamp = ColorProfile::new_from_slice(&bytes)
            .unwrap()
            .creation_date_time;
        assert_eq!(
            (stamp.year, stamp.month, stamp.day_of_the_month),
            (2000, 1, 1)
        );
        let mut external = bytes.clone();
        external[24..26].copy_from_slice(&2024u16.to_be_bytes());
        let mut info = Info::with_size(1, 1);
        info.color_type = if gray {
            ColorType::Grayscale
        } else {
            ColorType::Rgb
        };
        let samples: &[u8] = if gray { &[40] } else { &[40, 55, 70] };
        info.srgb = Some(png::SrgbRenderingIntent::Perceptual);
        assert_eq!(
            parse(&png_bytes(info.clone(), samples), SIZE).unwrap().icc,
            Some(bytes)
        );
        info.srgb = None;
        info.icc_profile = Some(Cow::Borrowed(&external));
        assert_eq!(
            parse(&png_bytes(info, samples), SIZE).unwrap().icc,
            Some(external)
        );
    }
}

#[test]
fn jpeg_rgb_and_gray_roundtrip_without_second_lossy_encode() {
    for rgb in [false, true] {
        let profile = if rgb {
            ColorProfile::new_srgb()
        } else {
            ColorProfile::new_gray_with_gamma(2.2)
        }
        .encode()
        .unwrap();
        let bytes = jpeg_bytes(rgb, Some(profile.clone()), false);
        let expected = image::load_from_memory(&bytes)
            .unwrap()
            .to_rgba8()
            .into_raw();
        let r = parse(&bytes, SIZE).unwrap();
        assert_eq!(r.rgba8(), expected);
        assert_eq!(r.icc, Some(profile));
        assert_eq!(r.pixels, (2, 1));
        assert_eq!(r.ink_bounds(), Some(((0, 0), r.size)));
        embedded(&r);
    }
}

#[test]
fn rejects_profile_conflicts_rotations_and_corruption() {
    let profile = ColorProfile::new_srgb().encode().unwrap();
    let mut info = Info::with_size(1, 1);
    info.color_type = ColorType::Grayscale;
    info.icc_profile = Some(Cow::Borrowed(&profile));
    assert!(
        parse(&png_bytes(info, &[0]), SIZE)
            .unwrap_err()
            .contains("ICC")
    );
    assert!(
        parse(&jpeg_bytes(false, Some(profile), false), SIZE)
            .unwrap_err()
            .contains("ICC")
    );
    assert!(
        parse(&jpeg_bytes(true, Some(vec![0; 156]), false), SIZE)
            .unwrap_err()
            .contains("ICC")
    );
    assert!(
        parse(&jpeg_bytes(true, None, true), SIZE)
            .unwrap_err()
            .contains("EXIF")
    );
    let mut info = Info::with_size(1, 1);
    info.color_type = ColorType::Rgb;
    info.exif_metadata = Some(Cow::Borrowed(ROTATED));
    assert!(
        parse(&png_bytes(info, &[1, 2, 3]), SIZE)
            .unwrap_err()
            .contains("EXIF")
    );
    let bytes = jpeg_bytes(false, None, false);
    assert!(parse(&bytes[..bytes.len() - 1], SIZE).is_err());
    assert!(parse(&bytes, None).is_err());
    assert!(parse(&bytes, Some((1, 0))).is_err());
    assert!(parse(&bytes, Some((-1, 1))).is_err());
}

#[test]
fn rejects_animation_cmyk_and_oversized_images() {
    let mut animated = Vec::new();
    let mut enc = png::Encoder::new(&mut animated, 1, 1);
    enc.set_animated(1, 0).unwrap();
    let mut w = enc.write_header().unwrap();
    w.write_image_data(&[0]).unwrap();
    w.finish().unwrap();
    assert!(parse(&animated, SIZE).unwrap_err().contains("animated"));
    let mut bytes = jpeg_bytes(true, None, false);
    let sof = bytes.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
    bytes[sof + 9] = 4;
    assert!(parse(&bytes, SIZE).unwrap_err().contains("CMYK"));
    bytes[sof + 9] = 3;
    bytes[sof + 5..sof + 9].fill(0xff);
    assert!(parse(&bytes, SIZE).unwrap_err().contains("dimensions"));
    assert!(check_size((6000, 6000), 8).is_err());
    assert!(parse(b"GIF89a", SIZE).is_err());
}

#[test]
fn svg_payload_preserves_srgb_and_alpha_but_strips_metadata() {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(ColorType::Rgba);
    encoder.set_depth(BitDepth::Sixteen);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Saturation);
    encoder
        .add_text_chunk("Comment".into(), "private".into())
        .unwrap();
    let mut w = encoder.write_header().unwrap();
    w.write_chunk(png::chunk::ChunkType(*b"pfAt"), b"hidden")
        .unwrap();
    w.write_image_data(&[0, 1, 0, 2, 0, 3, 0, 4]).unwrap();
    w.finish().unwrap();
    let image = parse(&bytes, SIZE).unwrap();
    let clean = image.srgb_png().unwrap();
    assert!(!clean.windows(4).any(|s| matches!(s, b"tEXt" | b"pfAt")));
    let reopened = parse(&clean, SIZE).unwrap();
    assert_eq!(reopened.samples, image.samples);
    assert_eq!(reopened.depth, 16);
    assert_eq!(reopened.alpha, image.alpha);
    assert_eq!(reopened.intent, Some(png::SrgbRenderingIntent::Saturation));
    assert!(
        parse(&jpeg_bytes(true, None, false), SIZE)
            .unwrap()
            .srgb_png()
            .is_err()
    );
}
