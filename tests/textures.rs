mod cli_result;
mod view;
use std::{fs, path::Path};
use view::run;

#[test]
fn registered_maps_and_independent_coverage() {
    let tmp = tempfile::tempdir().unwrap();
    let tag = tmp.path().join("tag");
    let entries = run(Path::new("tag"), &tag, "textures", true);
    for (i, name, x) in [(0, "front", 120), (1, "reverse", 430)] {
        let item = &entries["atlases"][i];
        assert_eq!(item["side"], name);
        assert_eq!(item["pixels"], serde_json::json!([550, 900]));
        let img = image::open(tag.join(item["file"].as_str().unwrap()))
            .unwrap()
            .into_rgba8();
        assert_eq!(img.get_pixel(x, 100).0[3], 0);
        assert_eq!(img.get_pixel(550 - x, 100).0[3], 255);
        if name == "front" {
            let orange = img.get_pixel(336, 294).0;
            assert!(
                orange[0] > 190 && orange[1] < 180 && orange[2] < 115,
                "{orange:?}"
            );
        }
    }
    let colors = tmp.path().join("colors");
    let entries = run(Path::new("swatches"), &colors, "textures", true);
    let mask = entries["atlases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["channel"] == "varnish")
        .unwrap();
    let img = image::open(colors.join(mask["file"].as_str().unwrap()))
        .unwrap()
        .into_luma8();
    for y in [100, 300] {
        for x in (100..1000).step_by(200) {
            assert_eq!(
                img.get_pixel(x, y)[0],
                if x == 900 && y == 300 { 255 } else { 0 }
            );
        }
    }
}
#[test]
fn changing_fold_angle_does_not_repaint_paper() {
    let tmp = tempfile::tempdir().unwrap();
    let entry = tmp.path().join("fold.pf");
    fs::write(
        tmp.path().join("geometry.pf"),
        include_bytes!("fixtures/geometry.pf"),
    )
    .unwrap();
    let source = include_str!("fixtures/fold.pf");
    let mut last = None;
    for angle in ["90deg", "0deg"] {
        fs::write(&entry, source.replace("90deg", angle)).unwrap();
        let dir = tmp.path().join("out");
        let data = run(&entry, &dir, "textures", true);
        let png = fs::read(dir.join(data["atlases"][0]["file"].as_str().unwrap())).unwrap();
        if let Some(prev) = last.replace(png) {
            assert!(last.as_ref().unwrap() == &prev);
        }
    }
    let conflict = tmp.path().join("cycle");
    let data = run(Path::new("conflict"), &conflict, "textures", true);
    assert!(
        conflict
            .join(data["atlases"][0]["file"].as_str().unwrap())
            .is_file()
    );
}
