//! Sample the published grayscale PDFs and PNGs independently at the same six cells.
use hayro::{RenderSettings, hayro_syntax::Pdf, vello_cpu::color::palette::css::WHITE};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};
mod cli_result;
mod view;
use view::run;

const CARD: &str = r##"import geometry as g
cell(x: Length): Region = g.rect(x, 4mm, 5mm, 4mm)

c = color.ink("Cyan")
red = color.ink("Signal Red", color.rgb("#FF0000"))
k = color.ink("Black")
black = color.tint([(k, 1.0)])
solid = color.tint([(red, 1.0)])
strip = g.rect(0mm, 4mm, 30mm, 4mm)
mark = draw.fill(cell(25mm), solid, overprint = true)
front = [
    draw.fill(strip, color.tint([(c, 0.6)])),
    draw.fill(strip, color.tint([(red, 0.8)]), overprint = true),
    draw.fill(cell(5mm), black, overprint = true),
    draw.fill(cell(10mm), color.tint([(c, 0.0), (k, 1.0)]), overprint = true),
    draw.fill(cell(15mm), black),
    draw.fill(cell(20mm), color.tint([(red, 0.5)]), overprint = true),
    draw.group([mark, mark], opacity = 0.5),
]
back = [
    draw.fill(cell(0mm), black),
    draw.fill(cell(5mm), solid),
    draw.fill(cell(10mm), color.tint([(c, 1.0)])),
]
sheet = g.rect(0mm, 0mm, 30mm, 8mm)
emit [part(form.fold([sheet]),

front = front, reverse = back, marks = [finish.varnish(sheet)])]
"##;

fn build(root: &Path) -> (PathBuf, Value) {
    fs::write(
        root.join("geometry.pf"),
        include_bytes!("fixtures/geometry.pf"),
    )
    .unwrap();
    fs::write(root.join("card.pf"), CARD).unwrap();
    let dir = root.join("out");
    let report = run(&root.join("card.pf"), &dir, "plates", true);
    (dir, report)
}

fn check_plate(dir: &Path, side: &Value, name: &str, expected: [u8; 6]) {
    let plates = side["plates"].as_array().unwrap();
    assert_eq!(plates.len(), 3);
    let plate = plates.iter().find(|p| p["name"] == name).unwrap();
    let png = image::open(dir.join(plate["png"].as_str().unwrap())).unwrap();
    let gray = png.as_luma8().unwrap();
    assert_eq!(gray.dimensions(), (300, 80));

    let bytes = fs::read(dir.join(plate["pdf"].as_str().unwrap())).unwrap();
    let doc = lopdf::Document::load_mem(&bytes).unwrap();
    assert_eq!(doc.get_pages().len(), 1);
    for stream in doc.objects.values().filter_map(|o| o.as_stream().ok()) {
        assert_ne!(
            stream
                .dict
                .get(b"Subtype")
                .and_then(lopdf::Object::as_name)
                .ok(),
            Some(b"Image".as_slice())
        );
    }
    let pdf = Pdf::new(bytes).unwrap();
    let settings = RenderSettings {
        x_scale: 254. / 72.,
        y_scale: 254. / 72.,
        width: Some(300),
        height: Some(80),
        bg_color: WHITE,
    };
    let raster = hayro::render(
        pdf.pages().first().unwrap(),
        &Default::default(),
        &Default::default(),
        &settings,
    );
    for (i, value) in expected.into_iter().enumerate() {
        let x = 25 + i * 50;
        let p = raster.data()[20 * 300 + x];
        for sample in [gray.get_pixel(x as u32, 20)[0], p.r, p.g, p.b] {
            assert!(
                sample.abs_diff(value) <= 1,
                "{name} cell {i}: {sample}, expected {value}"
            );
        }
    }
}

#[test]
fn composite_mix_and_reverse_reading_order() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, report) = build(tmp.path());
    let sides = report["sides"].as_array().unwrap();
    assert_eq!(sides.len(), 2);
    let side = |id: &str| sides.iter().find(|s| s["side"] == id).unwrap();
    let front = side("part-1-front");
    let back = side("part-1-reverse");

    // Base, K overprint, explicit zero C, knockout, 50% tint, one 50% group over 80%.
    check_plate(&dir, front, "Cyan", [102, 102, 255, 255, 102, 102]);
    check_plate(&dir, front, "Signal Red", [51, 51, 51, 255, 128, 26]);
    check_plate(&dir, front, "Black", [255, 0, 0, 0, 255, 255]);
    check_plate(&dir, back, "Black", [0, 255, 255, 255, 255, 255]);
    check_plate(&dir, back, "Signal Red", [255, 0, 255, 255, 255, 255]);
    check_plate(&dir, back, "Cyan", [255, 255, 0, 255, 255, 255]);

    let preview = |side: &Value| {
        image::open(dir.join(side["preview"].as_str().unwrap()))
            .unwrap()
            .into_rgba8()
    };
    let front = preview(front);
    let back = preview(back);
    assert_eq!(front.get_pixel(25, 20).0, [102, 51, 51, 255]);
    assert_eq!(front.get_pixel(25, 60).0, [255; 4]);
    assert_eq!(back.get_pixel(25, 20).0, [0, 0, 0, 255]);
    assert_eq!(back.get_pixel(75, 20).0, [255, 0, 0, 255]);
    assert_eq!(back.get_pixel(125, 20).0, [0, 255, 255, 255]);
}

#[test]
fn unseparated_back_does_not_replace_the_published_set() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (dir, report) = build(root);
    let previews = report["sides"].as_array().unwrap();
    let snapshot = || {
        previews
            .iter()
            .map(|s| fs::read(dir.join(s["preview"].as_str().unwrap())).unwrap())
            .collect::<Vec<_>>()
    };
    let good = snapshot();
    for color in [r##"color.rgb("#FF0000")"##, "color.lab(50.0, 40.0, 20.0)"] {
        let source = CARD.replace("cell(5mm), solid", &format!("cell(5mm), {color}"));
        fs::write(root.join("card.pf"), source).unwrap();
        let error = run(&root.join("card.pf"), &dir, "plates", false);
        assert!(error.to_string().contains("separation"), "{error}");
        assert_eq!(snapshot(), good);
    }
}

#[cfg(feature = "typeset")]
#[test]
fn typst_process_text_spot_text_and_knockout_remain_vector() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("geometry.pf"),
        include_bytes!("fixtures/geometry.pf"),
    )
    .unwrap();
    fs::write(
        root.join("duo.pf"),
        r##"import geometry as g
red = color.ink("Signal Red", color.rgb("#F1371B"))
field = draw.fill(g.rect(40mm, 0mm, 20mm, 20mm), color.tint([(red, 1.0)]))
label = art.typst("duo.typ", size = (60mm, 20mm))
sheet = form.fold([g.rect(0mm, 0mm, 60mm, 20mm)])
emit [part(sheet, front = [field, label.layer])]"##,
    )
    .unwrap();
    fs::write(
        root.join("duo.typ"),
        r##"#let red = color.spot("Signal Red", rgb("#F1371B"))
#set text(font: "Libertinus Serif", weight: "bold", size: 14mm)
#place(left + top, dx: 4mm, dy: 4mm, text(fill: cmyk(0%, 0%, 0%, 100%), "K"))
#place(left + top, dx: 24mm, dy: 4mm, text(fill: red.tint(100%), "R"))
#place(left + top, dx: 44mm, dy: 4mm, text(fill: cmyk(0%, 0%, 0%, 0%), "O"))"##,
    )
    .unwrap();
    let out = root.join("duo");
    let meta = run(&root.join("duo.pf"), &out, "plates", true);
    assert_eq!(meta["inks"], serde_json::json!(["Black", "Signal Red"]));
    let root = out;
    for plate in meta["sides"][0]["plates"].as_array().unwrap() {
        let doc = lopdf::Document::load(root.join(plate["pdf"].as_str().unwrap())).unwrap();
        assert!(
            doc.objects
                .values()
                .filter_map(|o| o.as_dict().ok())
                .any(|d| d.has_type(b"Font"))
        );
        let img = image::open(root.join(plate["png"].as_str().unwrap()))
            .unwrap()
            .into_luma8();
        let mut dark = [0usize; 3];
        for (x, _, pixel) in img.enumerate_pixels() {
            dark[(x / 200) as usize] += usize::from(pixel[0] < 128);
        }
        if plate["name"] == "Black" {
            assert!(dark[0] > 100 && dark[1..] == [0, 0], "{dark:?}");
        } else {
            assert!(
                dark[0] == 0 && dark[1] > 100 && (20000..39900).contains(&dark[2]),
                "{dark:?}"
            );
        }
    }
}
