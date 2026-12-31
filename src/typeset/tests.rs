use super::*;
use lopdf::{Document, Object};
use std::cell::Cell;

fn fragment(source: &str) -> Job {
    let file = "art/title.typ".to_owned();
    Job {
        inputs: [(file.clone(), source.as_bytes().to_vec())].into(),
        file,
        params: Default::default(),
        size: Some((58_000_000, 20_000_000)),
    }
}

fn label(name: &str) -> Job {
    let mut job = fragment(include_str!("../../tests/fixtures/measure/mark.typ"));
    job.size = None;
    job.params.insert("name".into(), name.into());
    job.inputs.insert(
        "art/style.typ".into(),
        include_bytes!("../../tests/fixtures/measure/style.typ").to_vec(),
    );
    job
}

#[test]
fn natural_measurement_and_snapshot_isolation() {
    for (name, width) in [("PINE", 10_864_000), ("PINE TREE", 22_869_000)] {
        let out = layout(&label(name)).unwrap();
        assert!(out.width.abs_diff(width) <= 2000, "{name} {}", out.width);
        assert!(
            out.height.abs_diff(3_819_000) <= 2000,
            "{name} {}",
            out.height
        );
        assert!(out.baseline.is_some_and(|b| b > 0 && b < out.height));
    }
    let mut job = label("#pagebreak()");
    let out = layout(&job).unwrap();
    let pdf = Document::load_mem(&out.pdf).unwrap();
    assert!(pdf.extract_text(&[1]).unwrap().contains("#pagebreak()"));
    job.inputs.remove("art/style.typ");
    assert!(layout(&job).unwrap_err().contains("art/style.typ"));
}

#[test]
fn fixed_title_has_embedded_text_process_black_and_spot_color() {
    let mut job = fragment(include_str!("../../tests/fixtures/carton/title.typ"));
    for (name, count, expected) in [
        ("PINE", "24", "6×4=24"),
        ("PINE", "36", "6×6=36"),
        ("PINE", "25", "25PCS"),
        ("FIR", "12", "6×2=12"),
    ] {
        job.params = [
            ("name".into(), name.into()),
            ("pieces".into(), count.into()),
        ]
        .into();
        let out = layout(&job).unwrap();
        assert_eq!(Some((out.width, out.height)), job.size);
        assert_eq!(out.baseline, None);
        let mut doc = Document::load_mem(&out.pdf).unwrap();
        assert_eq!(doc.get_pages().len(), 1);
        let id = doc.get_pages()[&1];
        let page = doc.get_dictionary(id).unwrap();
        let media = page.get(b"MediaBox").unwrap().as_array().unwrap();
        for (index, mm) in [(0, 58.0), (1, 20.0)] {
            let pt =
                media[index + 2].as_float_f64().unwrap() - media[index].as_float_f64().unwrap();
            assert!((pt * 25.4 / 72.0 - mm).abs() <= 0.002);
        }
        let text = doc
            .extract_text(&[1])
            .unwrap()
            .split_whitespace()
            .collect::<String>();
        assert!(text.contains(name) && text.contains(expected), "{text}");
        let spot = Cell::new(false);
        let fonts = Cell::new(0);
        doc.traverse_objects(|obj| match obj {
            Object::Array(items)
                if items.len() >= 2 && items[0].as_name().ok() == Some(b"Separation") =>
            {
                if items[1].as_name().ok() == Some(b"Pine Green") {
                    spot.set(true);
                }
            }
            Object::Dictionary(d) if d.has_type(b"FontDescriptor") => {
                assert!(d.has(b"FontFile2") || d.has(b"FontFile3"));
                fonts.set(fonts.get() + 1);
            }
            Object::Stream(s) => assert_ne!(
                s.dict.get(b"Subtype").and_then(Object::as_name).ok(),
                Some(&b"Image"[..])
            ),
            _ => {}
        });
        assert!(
            spot.get() && fonts.get() >= 2,
            "spot={spot:?} fonts={fonts:?}"
        );
        let content = String::from_utf8_lossy(&doc.get_page_content(id)).into_owned();
        assert!(
            content.contains("0 0 0 1 k") && content.contains("1 scn"),
            "{content}"
        );
    }
}

#[test]
fn rejects_page_overrides_and_plugins_even_via_std_or_eval() {
    for (src, expected) in [
        ("#set page(margin: 0pt)\nA", "page"),
        ("#let p = std.page\n#set p(width: 58mm)\nA", "page"),
        ("#plugin(bytes((0, 97, 115, 109, 1, 0, 0, 0)))", "plugin"),
        ("#let p = std.plugin\n#p(bytes(()))", "plugin"),
        ("#eval(\"std.plugin\")", "plugin"),
    ] {
        let error = layout(&fragment(src)).unwrap_err();
        assert!(error.contains(expected), "{src}: {error}");
    }
}

#[test]
fn imports_stay_in_snapshot_and_report_dependency_location() {
    let mut job = fragment("#include \"../meta/part.typ\"");
    job.inputs.insert(
        "meta/part.typ".into(),
        b"OK\n#read(\"not-here.txt\")".to_vec(),
    );
    let error = layout(&job).unwrap_err();
    assert!(
        error.contains("meta/part.typ:2:") && error.contains("meta/not-here.txt"),
        "{error}"
    );
    for src in [
        "#read(\"/config.toml\")",
        "#import \"@preview/example:0.1.0\": *",
        "#datetime.today()",
        "#image(\"photo.png\")",
    ] {
        assert!(layout(&fragment(src)).is_err(), "{src}");
    }
    for path in [
        "",
        "/a.typ",
        "a//b.typ",
        "a/../b.typ",
        "../a.typ",
        "a\\b.typ",
    ] {
        assert!(virtual_path(path).is_err(), "{path}");
    }
}

#[test]
fn lengths_round_once_to_even_and_unstable_layouts_are_rejected() {
    for (pt, expected) in [(9.0 / 16.0, 198_438), (27.0 / 16.0, 595_312)] {
        assert_eq!(nm(Abs::pt(pt)).unwrap(), expected);
        assert_eq!(nm(Abs::pt(-pt)).unwrap(), -expected);
    }
    assert!(nm(Abs::inf()).is_err());
    let job = fragment("#context if query(<again>).len() == 0 [#box[PINE]<again>]");
    let error = layout(&job).unwrap_err();
    assert!(
        error.contains("did not stabilize") || error.contains("did not converge"),
        "{error}"
    );
}

#[test]
fn nested_image_uses_the_referencing_files_directory() {
    let mut job = fragment("#include \"../art/cafe\u{301}.typ\"");
    job.inputs.insert(
        "art/café.typ".into(),
        b"#image(\"pine.svg\", width: 4mm)".to_vec(),
    );
    let path = "art/pine.svg";
    job.inputs.insert(
        path.into(),
        include_bytes!("../../tests/fixtures/carton/pine.svg").to_vec(),
    );
    assert!(layout(&job).unwrap().baseline.is_none());
    job.inputs.insert(path.into(), br#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><image xlink:href="absent.png" width="10" height="10"/></svg>"#.to_vec());
    let error = layout(&job).unwrap_err();
    assert!(error.contains("art/absent.png"), "{error}");
}

#[test]
fn rejects_bad_main_and_only_decodes_requested_sources() {
    let mut job = fragment("PINE");
    job.inputs.insert("art/extra.typ".into(), vec![0xff]);
    layout(&job).unwrap();
    job.file = "art/extra.typ".into();
    assert!(layout(&job).unwrap_err().contains("UTF-8"));
    job.file = "missing.typ".into();
    assert!(layout(&job).unwrap_err().contains("missing.typ"));
    job.file = "art/extra.txt".into();
    assert!(layout(&job).unwrap_err().contains(".typ"));
    job.file = "art/title.typ".into();
    job.size = Some((0, 1_000_000));
    assert!(layout(&job).unwrap_err().contains("must be positive"));
}

#[test]
fn rejects_unknown_font_missing_glyph_extra_page_and_overflow() {
    let pages = fragment(include_str!("../../tests/fixtures/measure/pages.typ"));
    assert!(layout(&pages).unwrap_err().contains("2 pages"));
    for (src, expected) in [
        ("#set text(font: \"Absent Family\")\nPINE", "unknown font"),
        ("\u{677e}", "missing glyph"),
        ("#place(dx: 59mm)[PINE]", "overflows"),
        (
            "#rect(width: 60mm, height: 3mm, stroke: none, fill: red)",
            "overflows",
        ),
    ] {
        let error = layout(&fragment(src)).unwrap_err();
        assert!(
            error.contains("art/title.typ") && error.contains(expected),
            "{src}: {error}"
        );
    }
    let mut empty = fragment("");
    empty.size = None;
    assert!(layout(&empty).is_err());
}

#[test]
fn baseline_is_the_unique_horizontal_line_measured_from_the_bottom() {
    let plain = layout(&fragment("PINE")).unwrap();
    let nested = layout(&fragment("#box[#move(dy: 2mm)[PINE]]")).unwrap();
    assert_eq!(
        plain.baseline.unwrap() - nested.baseline.unwrap(),
        2_000_000
    );
    for src in [
        "",
        "PINE\n\nTREE",
        "#place(center + horizon, rotate(30deg)[PINE])",
    ] {
        assert_eq!(layout(&fragment(src)).unwrap().baseline, None, "{src}");
    }
}

#[test]
fn document_owns_its_pages_and_uses_the_declared_snapshot() {
    let mut job = fragment(
        r#"#set document(date: none)
#set page(margin: 2mm, fill: none)
#page(width: 36mm, height: 14mm)[Front]
#page(width: 42mm, height: 22mm)[#include "label.typ"]"#,
    );
    job.size = None;
    assert!(document(&job, vec![]).unwrap_err().contains("label.typ"));
    job.inputs.insert("art/label.typ".into(), b"Back".to_vec());
    let data = document(&job, vec![]).unwrap();
    let pdf = Document::load_mem(&data).unwrap();
    assert_eq!(pdf.get_pages().len(), 2);
    for (n, width, label) in [(1, 36., "Front"), (2, 42., "Back")] {
        let page = pdf.get_dictionary(pdf.get_pages()[&n]).unwrap();
        let media = page.get(b"MediaBox").unwrap().as_array().unwrap();
        let pt = media[2].as_float_f64().unwrap() - media[0].as_float_f64().unwrap();
        assert!((pt * 25.4 / 72. - width).abs() < 0.002);
        assert!(pdf.extract_text(&[n]).unwrap().contains(label));
    }
    assert!(layout(&job).unwrap_err().contains("page"));
}

#[test]
fn document_ink_can_extend_to_each_bleed_edge() {
    let source = r#"#set page(width: 30mm, height: 40mm, margin: 0mm,
  bleed: (left: 1mm, right: 2mm, top: 3mm, bottom: 4mm))
#place(top + left, dx: -1mm, dy: -3mm,
  rect(width: 33mm, height: 47mm, fill: blue, stroke: none))"#;
    document(&fragment(source), vec![]).unwrap();
    for (from, to) in [
        ("-1mm", "-2mm"),
        ("-3mm", "-4mm"),
        ("33mm", "34mm"),
        ("47mm", "48mm"),
    ] {
        let job = fragment(&source.replace(from, to));
        assert!(document(&job, vec![]).unwrap_err().contains("overflows"));
    }
}

#[test]
fn document_fonts_do_not_extend_file_access_or_enable_plugins() {
    let fonts = || {
        vec![
            ByteBuf::from(FACES[1].to_vec()),
            ByteBuf::from(FACES[0].to_vec()),
        ]
    };
    let job = fragment("Printarium");
    let snapshot = Snapshot::new(&job, Some(fonts())).unwrap();
    assert_eq!(snapshot.font(0).unwrap(), FONTS[1]);
    assert_eq!(snapshot.font(1).unwrap(), FONTS[0]);
    assert_eq!(snapshot.font(2).unwrap(), FONTS[0]);
    assert!(
        document(&job, vec![ByteBuf::from(vec![0, 1, 2])])
            .unwrap_err()
            .contains("font")
    );
    for (source, reason) in [
        (
            "#read(\"LibertinusSerif-Bold.otf\", encoding: none).len()",
            "undeclared Typst input",
        ),
        ("#eval(\"std.plugin\")", "plugin"),
        (
            "#import \"@preview/example:0.1.0\": *",
            "external Typst packages are disabled",
        ),
        ("#datetime.today()", "current date"),
        ("First#pagebreak()\u{677e}", "missing glyph"),
    ] {
        let error = document(&fragment(source), fonts()).unwrap_err();
        assert!(error.contains(reason), "{source}: {error}");
    }
}
