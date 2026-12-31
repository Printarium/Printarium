//! Inspect published files as a PDF consumer, through the same CLI used by authors.
use lopdf::{Document, Object, Stream, content::Content};
mod cli_result;
mod view;
use std::{fs, path::Path};
use view::run;

fn page_box(doc: &Document, key: &[u8]) -> [f64; 4] {
    let pages = doc.get_pages();
    assert_eq!(pages.len(), 1);
    let page = doc.get_dictionary(pages[&1]).unwrap();
    let rect = page.get(key).unwrap().as_array().unwrap();
    std::array::from_fn(|i| rect[i].as_float_f64().unwrap() * 25.4 / 72.)
}
fn streams<'a>(doc: &'a Document, subtype: &'a [u8]) -> impl Iterator<Item = &'a Stream> {
    doc.objects
        .values()
        .filter_map(|obj| obj.as_stream().ok())
        .filter(move |s| s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(subtype))
}
fn page_ops(doc: &Document) -> Content {
    Content::decode(&doc.get_page_content(doc.get_pages()[&1])).unwrap()
}

#[test]
fn artwork_keeps_bleed_original_images_and_the_last_good_set() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::write(path("geometry.pf"), include_bytes!("fixtures/geometry.pf")).unwrap();
    let entry = path("cards.pf");
    fs::write(
        &entry,
        r##"import geometry as g
background = draw.fill(g.rect(-5mm, -2mm, 39mm, 16mm), color.rgb("#71AF97"))
png = art.raster("color.png", size = (2mm, 1mm))
jpg = art.raster("gray.jpg", size = (3mm, 1mm))
emit [part(form.fold([g.rect(0mm, 0mm, 30mm, 12mm)]),

front = [background, png.layer, g.at(jpg.layer, 10mm, 3mm)])]
"##,
    )
    .unwrap();

    let mut enc = png::Encoder::new(fs::File::create(path("color.png")).unwrap(), 2, 1);
    enc.set_color(png::ColorType::Rgba);
    enc.set_source_srgb(png::SrgbRenderingIntent::RelativeColorimetric);
    enc.write_header()
        .unwrap()
        .write_image_data(&[1, 2, 3, 64, 255, 255, 255, 0])
        .unwrap();
    image::codecs::jpeg::JpegEncoder::new(fs::File::create(path("gray.jpg")).unwrap())
        .encode(&[5, 95, 225], 3, 1, image::ExtendedColorType::L8)
        .unwrap();
    let gray = image::open(path("gray.jpg")).unwrap().to_luma8().into_raw();

    let folder = path("published");
    run(&entry, &folder, "artwork", true);
    assert!(!folder.join("part-1-reverse.pdf").exists());
    assert!(!folder.join("part-1-tool.pdf").exists());
    let pdf = folder.join("part-1-front.pdf");
    let bytes = fs::read(&pdf).unwrap();
    let doc = Document::load_mem(&bytes).unwrap();
    let [x, y, u, v] = page_box(&doc, b"MediaBox");
    assert_eq!(page_box(&doc, b"BleedBox"), [x, y, u, v]);
    let [l, b, r, t] = page_box(&doc, b"TrimBox");
    for (extent, expected) in [(l - x, 5.), (b - y, 2.), (u - r, 4.), (v - t, 2.)] {
        assert!(
            (extent - expected).abs() < 0.002,
            "bleed {extent}, expected {expected}"
        );
    }
    assert!(
        u - x >= 38.998 && v - y >= 15.998,
        "bleed cropped: {x} {y} {u} {v}"
    );
    let images: Vec<_> = streams(&doc, b"Image").collect();
    let color = images.iter().find(|im| im.dict.has(b"SMask")).unwrap();
    assert_eq!(color.get_plain_content().unwrap(), [1, 2, 3, 255, 255, 255]);
    let mask = color
        .dict
        .get_deref(b"SMask", &doc)
        .unwrap()
        .as_stream()
        .unwrap();
    assert_eq!(mask.get_plain_content().unwrap(), [64, 0]);
    let profile = color
        .dict
        .get_deref(b"ColorSpace", &doc)
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(profile[0].as_name().unwrap(), b"ICCBased");
    let jpeg = images
        .iter()
        .find(|im| im.dict.get(b"Width").unwrap().as_i64().unwrap() == 3)
        .unwrap();
    assert_eq!(
        jpeg.dict.get(b"ColorSpace").unwrap().as_name().unwrap(),
        b"DeviceGray"
    );
    assert_eq!(jpeg.get_plain_content().unwrap(), gray);

    fs::write(path("gray.jpg"), b"broken").unwrap();
    let failed = run(&entry, &folder, "artwork", false);
    assert!(failed.to_string().contains("gray.jpg"));
    assert_eq!(fs::read(&pdf).unwrap(), bytes);
}

#[test]
fn proof_reflects_the_hole_once_and_keeps_svg_vector() {
    use printarium::graphics::{IDENTITY, compose, point};
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("proof");
    let proof = run(Path::new("tag"), &folder, "proof", true);
    let die = Document::load(folder.join("part-1-tool.pdf")).unwrap();
    assert!(
        !page_ops(&die)
            .operations
            .iter()
            .any(|op| op.operator == "Do")
    );
    let sides = proof["sides"].as_array().unwrap();
    assert_eq!(sides.len(), 2);
    assert!(sides.iter().all(|s| s["clipped"] == true));
    for (side, hole) in [("front", 12.), ("reverse", 43.)] {
        let doc = Document::load(folder.join(format!("part-1-{side}.pdf"))).unwrap();
        let [x, y, u, v] = page_box(&doc, b"MediaBox");
        let [l, b, r, t] = page_box(&doc, b"TrimBox");
        for (a, expected) in [
            (u - x, 61.),
            (v - y, 96.),
            (r - l, 55.),
            (t - b, 90.),
            (l - x, 3.),
            (b - y, 3.),
        ] {
            assert!((a - expected).abs() < 0.002, "{side}: {a} != {expected}");
        }
        let mut transform = IDENTITY;
        let mut stack = Vec::new();
        let mut clipped = false;
        // Independently find both sides of the hole in the clipping path
        // and again in the overlaid dieline, in physical page coordinates.
        let mut edges = [[false; 2]; 2];
        let mut reverse_start = None;
        for op in page_ops(&doc).operations {
            let n = |i: usize| op.operands[i].as_float_f64().unwrap();
            match op.operator.as_str() {
                "q" => stack.push(transform),
                "Q" => transform = stack.pop().unwrap(),
                "cm" => transform = compose(transform, std::array::from_fn(n)).unwrap(),
                "W*" => clipped = true,
                "m" if clipped && side == "reverse" && reverse_start.is_none() => {
                    let (px, py) = point(transform, (n(0), n(1)));
                    reverse_start = Some((px * 25.4 / 72. - l, py * 25.4 / 72. - b));
                }
                "c" => {
                    let (px, py) = point(transform, (n(4), n(5)));
                    let (x, y) = (px * 25.4 / 72. - l, py * 25.4 / 72. - b);
                    if (y - 80.).abs() < 0.002 {
                        for (i, dx) in [-2.5, 2.5].into_iter().enumerate() {
                            edges[usize::from(clipped)][i] |= (x - hole - dx).abs() < 0.002;
                        }
                    }
                }
                _ => (),
            }
        }
        assert_eq!(edges, [[true; 2]; 2], "{side}: hole edges");
        if side == "reverse" {
            // The border itself is already authored in reading coordinates.
            let (x, y) = reverse_start.unwrap();
            assert!(
                (x - 9.).abs() < 0.002 && (y - 4.).abs() < 0.002,
                "border at ({x}, {y})"
            );
        }
        assert_eq!(streams(&doc, b"Image").count(), 0);
        if side == "front" {
            assert!(streams(&doc, b"Form").any(|s| {
                let path = Content::decode(&s.get_plain_content().unwrap())
                    .unwrap()
                    .operations;
                path.iter().any(|op| op.operator == "c")
                    && path
                        .iter()
                        .any(|op| matches!(op.operator.as_str(), "f" | "f*"))
            }));
        }
    }
}

#[test]
fn svg_roundtrip_and_failed_reverse_do_not_publish_a_partial_pair() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::write(path("geometry.pf"), include_bytes!("fixtures/geometry.pf")).unwrap();
    fs::write(path("pine.svg"), include_bytes!("fixtures/carton/pine.svg")).unwrap();
    let entry = path("main.pf");
    let source = r##"import geometry as g
front = art.svg("pine.svg")
rect = g.rect(0mm, 0mm, 25mm, 30mm)
green = color.rgb("#155444")
back = draw.fill(rect, green)
emit [part(form.fold([rect]), front = [front.layer], reverse = [back])]
"##;
    fs::write(&entry, source).unwrap();
    let folder = path("svg");
    run(&entry, &folder, "svg", true);
    let pair = ["front", "reverse"].map(|side| {
        let file = folder.join(format!("part-1-{side}.svg"));
        let xml = fs::read_to_string(&file).unwrap();
        let drawing = roxmltree::Document::parse(&xml).unwrap();
        let root = drawing.root_element();
        assert_eq!(root.attribute("viewBox"), Some("0 0 25 30"));
        assert_eq!(root.attribute("width"), Some("25mm"));
        assert_eq!(root.attribute("height"), Some("30mm"));
        assert!(!xml.contains("pine.svg"));
        let tree = usvg::Tree::from_str(&xml, &usvg::Options::default()).unwrap();
        assert!(!tree.root().children().is_empty());
        (file, xml)
    });
    let changed = source.replace(
        "draw.fill(rect, green)",
        r#"draw.fill(rect, color.tint([(color.ink("Pine Green", green), 1.0)]))"#,
    );
    fs::write(&entry, &changed).unwrap();
    let message = run(&entry, &folder, "svg", false).to_string();
    assert!(message.contains("spot"), "{message}");
    for (file, xml) in pair {
        assert_eq!(fs::read_to_string(file).unwrap(), xml);
    }
    let clean = path("failed");
    run(&entry, &clean, "svg", false);
    assert!(!clean.exists());
}

#[cfg(feature = "typeset")]
#[test]
fn typeset_bitmaps_are_audited_separately_from_direct_rasters() {
    use moxcms::{ColorProfile, LocalizableString, ProfileText, ToneReprCurve};

    // Same RGB primaries, identity transfer curves. Only the ICC minor
    // version differs, so assigning sRGB without conversion changes colour.
    let mut rgb = ColorProfile::new_srgb();
    rgb.cicp = None;
    rgb.description = Some(ProfileText::Localizable(vec![LocalizableString::new(
        "en".into(),
        "US".into(),
        "Synthetic linear RGB".into(),
    )]));
    rgb.red_trc = Some(ToneReprCurve::Lut(vec![]));
    rgb.green_trc = rgb.red_trc.clone();
    rgb.blue_trc = rgb.red_trc.clone();
    let mut profile = rgb.encode().unwrap();
    profile[8..12].copy_from_slice(&[4, 0x20, 0, 0]);
    check_typeset_images(&profile, true);
    profile[9] = 0x30;
    check_typeset_images(&profile, false);
}

#[cfg(feature = "typeset")]
fn check_typeset_images(profile: &[u8], preserved: bool) {
    use image::{ExtendedColorType, ImageEncoder};
    use sha2::{Digest, Sha256};
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    let pixels = [128; 6];
    let mut info = png::Info::with_size(2, 1);
    info.color_type = png::ColorType::Rgb;
    info.icc_profile = Some(profile.into());
    png::Encoder::with_info(fs::File::create(path("a.png")).unwrap(), info)
        .unwrap()
        .write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();
    let mut jpeg = image::codecs::jpeg::JpegEncoder::new(fs::File::create(path("b.jpg")).unwrap());
    jpeg.set_icc_profile(profile.to_vec()).unwrap();
    jpeg.write_image(&pixels, 2, 1, ExtendedColorType::Rgb8)
        .unwrap();
    fs::write(path("geometry.pf"), include_bytes!("fixtures/geometry.pf")).unwrap();
    fs::write(
        path("main.pf"),
        r#"import geometry as g
item = art.typst("place.typ",size = (24mm, 12mm), inputs = ["a.png", "b.jpg"])
emit [part(form.fold([g.rect(0mm,0mm,24mm,12mm)]),front = [item.layer])]
"#,
    )
    .unwrap();
    fs::write(
        path("place.typ"),
        r##"#stack(dir: ltr, spacing: 0mm, image("a.png", width: 8mm), image("b.jpg", width: 8mm))"##,
    )
    .unwrap();
    let folder = path("output");
    let report = run(&path("main.pf"), &folder, "artwork", true);
    assert_eq!(
        report["sides"][0]["placements"][0]["nested_image_check"],
        "unverified"
    );
    assert_eq!(
        report["sides"][0]["placements"][0]["transformed_overflow"],
        "unverified"
    );
    let doc = Document::load(folder.join("part-1-front.pdf")).unwrap();
    let images: Vec<_> = streams(&doc, b"Image").collect();
    assert_eq!(images.len(), 2);
    let mut kinds = [false; 2];
    for img in images {
        assert_eq!(img.dict.get(b"Width").unwrap().as_i64().unwrap(), 2);
        assert_eq!(img.dict.get(b"Height").unwrap().as_i64().unwrap(), 1);
        let space = img
            .dict
            .get_deref(b"ColorSpace", &doc)
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(space[0].as_name().unwrap(), b"ICCBased");
        let stream = doc.dereference(&space[1]).unwrap().1.as_stream().unwrap();
        assert_eq!(stream.dict.get(b"N").unwrap().as_i64().unwrap(), 3);
        let embedded = stream.get_plain_content().unwrap();
        // Pinned upstream behaviour, not a fidelity guarantee. See docs/quality/upstream.md.
        if preserved {
            assert_eq!(embedded, profile);
        } else {
            assert!(
                matches!(
                    format!("{:x}", Sha256::digest(&embedded)).as_str(),
                    "af4efe28f6d311799865f325ba39184a2e978b113ca74124d60af7de22b105f4"
                        | "c56e1685d888f5edb92fe07f2750f387f8fe8e91b32ff8fb0b56bfbbb9458353"
                ),
                "{:x}",
                Sha256::digest(&embedded)
            );
        }
        match img.dict.get(b"Filter").unwrap().as_name().unwrap() {
            b"FlateDecode" => {
                assert_eq!(img.get_plain_content().unwrap(), pixels);
                kinds[0] = true;
            }
            b"DCTDecode" => {
                assert_eq!(img.content, fs::read(path("b.jpg")).unwrap());
                kinds[1] = true;
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(kinds, [true, true]);
}

#[cfg(feature = "typeset")]
#[test]
fn pine_title_keeps_text_fonts_spot_and_process_black() {
    use std::cell::Cell;
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("proof");
    run(Path::new("flat"), &folder, "proof", true);
    assert!(folder.join("tape-front.pdf").is_file());
    assert!(folder.join("tape-tool.pdf").is_file());
    let mut doc = Document::load(folder.join("body-front.pdf")).unwrap();
    assert_eq!(streams(&doc, b"Image").count(), 0);
    let fonts = Cell::new(0);
    let spot = Cell::new(false);
    doc.traverse_objects(|obj| match obj {
        Object::Array(items)
            if items.len() >= 2
                && items[0].as_name().ok() == Some(b"Separation")
                && items[1].as_name().ok() == Some(b"Pine Green") =>
        {
            spot.set(true)
        }
        Object::Dictionary(d) if d.has_type(b"FontDescriptor") => {
            assert!(d.has(b"FontFile2") || d.has(b"FontFile3"));
            fonts.set(fonts.get() + 1);
        }
        _ => (),
    });
    assert!(
        fonts.get() >= 2 && spot.get(),
        "fonts={fonts:?}, spot={spot:?}"
    );
    assert!(streams(&doc, b"Form").any(|form| {
        let bytes = form.get_plain_content().unwrap();
        let text = String::from_utf8_lossy(&bytes);
        text.contains("0 0 0 1 k")
            && text.contains("1 scn")
            && text.contains("BT")
            && (text.contains("TJ") || text.contains("Tj"))
    }));
}
