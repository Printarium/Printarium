//! Independent point checks on the ten swatches of a published print PDF.
mod cli_result;
use lopdf::{Dictionary, Document, Object, content::Content};
use std::fs;
use std::path::Path;
#[path = "../src/icc/fixtures.rs"]
mod fixtures;

const PLATES: [&[u8]; 6] = [
    b"Cyan",
    b"Magenta",
    b"Yellow",
    b"Black",
    b"Pine Green",
    b"Opaque White",
];
type Samples = [Option<[f64; 6]>; 10]; // Lab remains unconverted.
fn values(objects: &[Object]) -> Vec<f64> {
    objects.iter().map(|o| o.as_float_f64().unwrap()).collect()
}
fn plate(name: &Object) -> usize {
    PLATES
        .iter()
        .position(|p| *p == name.as_name().unwrap())
        .unwrap()
}

fn colorants(doc: &Document, space: &[Object]) -> Vec<usize> {
    match space[0].as_name().unwrap() {
        b"DeviceN" => {
            let ids: Vec<_> = space[1].as_array().unwrap().iter().map(plate).collect();
            assert!(ids == [3] || ids == [0, 3], "{ids:?}");
            assert_eq!(space[2].as_name().unwrap(), b"DeviceCMYK");
            // Match the sampled alternate's corner order to the colorant names.
            let f = doc.dereference(&space[3]).unwrap().1.as_stream().unwrap();
            assert_eq!(f.dict.get(b"FunctionType").unwrap().as_i64().unwrap(), 0);
            assert_eq!(f.dict.get(b"BitsPerSample").unwrap().as_i64().unwrap(), 8);
            let mut expected = Vec::new();
            for corner in 0..1 << ids.len() {
                let mut cmyk = [0u8; 4];
                for (i, &id) in ids.iter().enumerate() {
                    if corner & (1 << i) != 0 {
                        cmyk[id] = 255;
                    }
                }
                expected.extend(cmyk);
            }
            assert_eq!(f.get_plain_content().unwrap(), expected);
            ids
        }
        b"Separation" => {
            let id = plate(&space[1]);
            assert!(matches!(id, 4 | 5));
            let alternate = space[2].as_array().unwrap();
            let f = space[3].as_dict().unwrap();
            assert_eq!(f.get(b"FunctionType").unwrap().as_i64().unwrap(), 2);
            assert_eq!(f.get(b"N").unwrap().as_i64().unwrap(), 1);
            let solid = values(f.get(b"C1").unwrap().as_array().unwrap());
            if id == 4 {
                assert_eq!(alternate[0].as_name().unwrap(), b"ICCBased");
                let rgb = solid
                    .iter()
                    .map(|c| (c * 255.).round() as u8)
                    .collect::<Vec<_>>();
                assert_eq!(rgb, [21, 84, 68]);
            } else {
                assert_eq!(alternate[0].as_name().unwrap(), b"Lab");
                assert_eq!(solid, [100., 0., 0.]);
            }
            vec![id]
        }
        b"Lab" => vec![],
        other => panic!("unsupported color space {other:?}"),
    }
}

#[derive(Clone, Default)]
struct State {
    over: bool,
    alpha: Option<f64>,
    ids: Vec<usize>,
    paint: Vec<(usize, f64)>,
}

// Restrict the reader to the fixture's checked matrix, axis-aligned rectangles,
// and one non-isolated group. Reject unrecognized operators rather than skip them.
fn sample(doc: &Document, res: &Dictionary, data: &[u8], grid: &mut Samples, group: bool) {
    let resource = |kind: &[u8], name: &Object| {
        res.get(kind)
            .unwrap()
            .as_dict()
            .unwrap()
            .get_deref(name.as_name().unwrap(), doc)
            .unwrap()
    };
    let mut saved = Vec::new();
    let mut s = State::default();
    let mut path = Vec::new();
    let mut mm = group;
    for op in Content::decode(data).unwrap().operations {
        let a = &op.operands;
        match op.operator.as_str() {
            "q" => saved.push(s.clone()),
            "Q" => s = saved.pop().unwrap(),
            "cm" => {
                assert!(!mm);
                assert_eq!(a.len(), 6);
                for (v, expected) in values(a)
                    .iter()
                    .zip([72. / 25.4, 0., 0., 72. / 25.4, 0., 0.])
                {
                    assert!((v - expected).abs() < 1e-6);
                }
                mm = true;
            }
            "gs" => {
                let gs = resource(b"ExtGState", &a[0]).as_dict().unwrap();
                if let Ok(alpha) = gs.get(b"ca") {
                    assert!(!group);
                    s.alpha = Some(alpha.as_float_f64().unwrap());
                } else {
                    assert_eq!(gs.get(b"OPM").unwrap().as_i64().unwrap(), 0);
                    s.over = gs.get(b"op").unwrap().as_bool().unwrap();
                    assert!(s.over && gs.get(b"OP").unwrap().as_bool().unwrap());
                }
            }
            "cs" => s.ids = colorants(doc, resource(b"ColorSpace", &a[0]).as_array().unwrap()),
            "k" => {
                assert_eq!(a.len(), 4);
                s.paint = values(a).into_iter().enumerate().collect();
            }
            "scn" => {
                if s.ids.is_empty() {
                    assert_eq!(values(a), [42., -32., 18.]);
                } else {
                    assert_eq!(s.ids.len(), a.len());
                }
                s.paint = s.ids.iter().copied().zip(values(a)).collect();
            }
            "m" | "l" => path.push(values(a)),
            "h" => {
                if path.len() == 5 && path.first() == path.last() {
                    path.pop();
                }
                assert_eq!(path.len(), 4);
            }
            "f*" => {
                assert!(mm && s.alpha.is_none());
                let (x, y, r, t) = (path[0][0], path[0][1], path[2][0], path[2][1]);
                assert_eq!(path, [[x, y], [r, y], [r, t], [x, t]]);
                path.clear();
                for (i, cell) in grid.iter_mut().enumerate() {
                    let u = 10. + 20. * (i % 5) as f64;
                    let v = if i < 5 { 30. } else { 10. };
                    if u > x && u < r && v > y && v < t {
                        let mut out = if s.over { cell.unwrap() } else { [0.; 6] };
                        for &(id, tint) in &s.paint {
                            out[id] = tint;
                        }
                        *cell = (!s.paint.is_empty()).then_some(out);
                    }
                }
            }
            "Do" => {
                assert!(!group && mm);
                let form = resource(b"XObject", &a[0]).as_stream().unwrap();
                let g = form.dict.get(b"Group").unwrap().as_dict().unwrap();
                assert_eq!(g.get(b"S").unwrap().as_name().unwrap(), b"Transparency");
                assert!(!g.get(b"I").unwrap().as_bool().unwrap());
                assert!(!g.get(b"K").unwrap().as_bool().unwrap());
                assert!(!form.dict.has(b"Matrix"));
                let bbox = values(form.dict.get(b"BBox").unwrap().as_array().unwrap());
                assert!(bbox[0] <= 20. && bbox[1] <= 0. && bbox[2] >= 40. && bbox[3] >= 20.);
                let mut layer = *grid;
                sample(
                    doc,
                    form.dict.get(b"Resources").unwrap().as_dict().unwrap(),
                    &form.get_plain_content().unwrap(),
                    &mut layer,
                    true,
                );
                let alpha = s.alpha.unwrap();
                for (base, child) in grid.iter_mut().zip(layer) {
                    let (b, c) = (base.unwrap(), child.unwrap());
                    *base = Some(std::array::from_fn(|j| b[j] + alpha * (c[j] - b[j])));
                }
            }
            other => panic!("unexpected swatch operator {other}"),
        }
    }
    assert!(mm && saved.is_empty() && path.is_empty());
}

#[test]
fn swatch_pdf_preserves_selective_overprint_spots_and_point_tac() {
    let out = tempfile::tempdir().unwrap();
    let icc = fixtures::exchange_profile();
    fs::write(out.path().join("k.icc"), &icc).unwrap();
    let pm = out.path().join("sample.pm");
    for path in ["swatches.pf", "geometry.pf"] {
        fs::copy(
            Path::new("tests/fixtures").join(path),
            out.path().join(path),
        )
        .unwrap();
    }
    fs::write(
        &pm,
        r#"entry Doc "swatches.pf"
profile synthetic "k.icc"
export swatches from Doc.swatches
  format x4 synthetic"#,
    )
    .unwrap();
    let output = out.path().join("print");
    let report = cli_result::run(out.path(), ["build", "sample.pm", "--out", "print"], true);
    let print = report["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["role"] == "art")
        .unwrap();
    let candidate = fs::read(output.join(print["path"].as_str().unwrap())).unwrap();
    printarium::output_intent::inspect(&candidate, &icc).unwrap();
    let wrong = fixtures::narrow_rgb().encode().unwrap();
    assert!(printarium::output_intent::inspect(&candidate, &wrong).is_err());
    let doc = Document::load_mem(&candidate).unwrap();
    assert_eq!(doc.get_pages().len(), 1);
    let id = doc.get_pages()[&1];
    let page = doc.get_dictionary(id).unwrap();
    let media = values(page.get(b"MediaBox").unwrap().as_array().unwrap());
    for (pt, mm) in media.iter().zip([0., 0., 100., 40.]) {
        assert!((pt * 25.4 / 72. - mm).abs() < 0.002);
    }
    let mut grid = [Some([0.; 6]); 10];
    sample(
        &doc,
        page.get(b"Resources").unwrap().as_dict().unwrap(),
        &doc.get_page_content(id),
        &mut grid,
        false,
    );
    let expected = [
        [80, 30, 0, 0, 0, 0],
        [80, 30, 0, 100, 0, 0],
        [0, 30, 0, 100, 0, 0],
        [0, 0, 0, 100, 0, 0],
        [80, 30, 0, 0, 60, 0],
        [0, 0, 0, 0, 50, 0],
        [0, 0, 0, 0, 90, 0],
        [0, 0, 0, 0, 0, 100],
        [0; 6],
    ];
    for (cell, levels) in grid[..9].iter().zip(expected) {
        for (actual, level) in cell.unwrap().into_iter().zip(levels) {
            assert!(
                (actual * 100. - f64::from(level)).abs() < 0.0001,
                "{actual} vs {level}%"
            );
        }
    }
    assert!(grid[9].is_none());
    let tac = [1, 2].map(|i| (grid[i].unwrap()[..4].iter().sum::<f64>() * 100.).round() as u32);
    assert_eq!(tac, [210, 130]);
    assert_eq!(
        print["pages"][0]["source_tac"]["peak_percent"],
        f64::from(tac[0])
    );
    assert_eq!(tac.map(|v| v > 200), [true, false]);
    assert_eq!(tac.map(|v| v > 220), [false, false]);
}
