use printarium::{
    eval,
    ir::{Design, Layer},
    loader, pose, topology,
};
use std::{path::Path, process::Command};

fn design(source: &str) -> Design {
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/example.pf");
    let program =
        loader::load_with(&entry, None, &[(entry.clone(), source.into())].into()).unwrap();
    let prepared = eval::prepare(&program).unwrap();
    assert_eq!(prepared.inputs.len(), 1);
    prepared.design
}

#[test]
fn fit_contains_and_cover_clips_about_the_target_centre() {
    let d = design(
        r#"
from std.layout import align as a
g=art.frame((10mm, 20mm), [])
size=(30mm, 30mm)
at=(1mm, 2mm)
emit [part(paper.flat(size), front = [a.fit(g,at,size),a.cover(g,at,size)])]"#,
    );
    let layers = &d[0].front.layers;
    assert!(matches!(
        &*layers[0],
        Layer::Transform((1.5, 0., 0., 1.5, 8_500_000, 2_000_000), _)
    ));
    let Layer::Clip(_, draw) = &*layers[1] else {
        panic!()
    };
    assert!(matches!(
        &**draw,
        Layer::Transform((3., 0., 0., 3., 1_000_000, -13_000_000), _)
    ));
}

#[test]
fn compose_moves_a_cover_in_local_axes_and_counts_odd_leaves() {
    let d = design(
        r#"
from std.layout import pose as p
from std.binding import perfect
cover = perfect.cover((80mm,120mm),perfect.spine(31,0.1mm))
parent = ((10mm,0mm,0mm), (0.0,1.0,0.0), (0.0,0.0,1.0))
emit [instance("cover", part(cover),p.compose(parent,p.translate((1mm,2mm,3mm))))]"#,
    );
    let part = &d[0];
    assert_eq!(part.pose.origin, [13_000_000, 1_000_000, 2_000_000]);
    let top = topology::resolve(part).unwrap();
    assert_eq!(top.bounds.1, (161_600_000, 120_000_000));
    assert_eq!(top.marks.len(), 2);
    assert_eq!(pose::solve(part, &top).unwrap().len(), 3);
}

#[test]
fn partial_duplex_rows_keep_empty_slots_and_odd_parts_omit_the_back() {
    let d = design(
        r#"
from std.imposition import duplex
pages = for i in [1, 2, 3]
  frame(size(i * 10mm, 20mm), [])
emit sheets = duplex.pair(pages)
emit backs = duplex.turn(pages,2)"#,
    );
    let widths = d
        .iter()
        .map(|part| topology::resolve(part).unwrap().bounds.1.0 / 1_000_000)
        .collect::<Vec<_>>();
    assert_eq!(widths, [20, 30, 20, 10, 10, 30]);
    assert!(matches!(
        &*d[0].front.layers[0],
        Layer::Transform((1., 0., 0., 1., 5_000_000, 0), _)
    ));
    assert!(d[1].reverse.layers.is_empty());
}

#[test]
fn labels_build_as_one_two_ink_sheet() {
    let root = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_prtm"))
        .args(["build", "library/examples/labels.pf", "--json", "--out"])
        .arg(root.path().join("print"))
        .output()
        .unwrap();
    let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(out.status.success(), "{result}");
    let pages = &result["files"][0]["pages"];
    assert_eq!(pages[0]["trim_mm"], serde_json::json!([132.0, 116.0]));
    assert_eq!(
        pages[0]["inks"],
        serde_json::json!(["Orbit Blue", "Solar Orange"])
    );
    assert_eq!(pages[1]["inks"], serde_json::json!(["Orbit Blue"]));
    let pdf = lopdf::Document::load(root.path().join("print/labels.pdf")).unwrap();
    assert_eq!(pdf.get_pages().len(), 2);
}

#[test]
fn saddle_pads_seven_pages_and_clips_creep_to_each_panel() {
    let d = design(
        r#"
from std.binding import saddle
pages=repeat(art.frame((60mm,90mm),[]),7)
emit sheets = saddle.impose_with_creep(pages,0.1mm)
"#,
    );
    assert_eq!(d.len(), 2);
    for (sheet, shift) in d.iter().zip([0, 100_000]) {
        for layers in [&sheet.front.layers, &sheet.reverse.layers] {
            for (layer, x) in layers.iter().zip([shift, 60_000_000 - shift]) {
                let Layer::Clip(_, placed) = &**layer else {
                    panic!()
                };
                let Layer::Transform(m, _) = &**placed else {
                    panic!()
                };
                assert_eq!(m.4, x);
            }
        }
    }
}
