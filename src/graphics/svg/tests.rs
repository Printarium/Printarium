use super::*;
use crate::graphics::point;
use lopdf::{Document, Object};

const PINE: &str = include_str!("../../../tests/fixtures/carton/pine.svg");
const SQUARE: Option<Point> = Some((25_000_000, 25_000_000));

fn bounds(svg: &Svg) -> Vec<[f64; 4]> {
    fn visit(group: &usvg::Group, tf: Transform, out: &mut Vec<[f64; 4]>) {
        for node in group.children() {
            match node {
                usvg::Node::Group(g) => visit(g, tf, out),
                usvg::Node::Path(p) => {
                    let b = p.abs_bounding_box();
                    let (x, y) = point(tf, (f64::from(b.left()), f64::from(b.bottom())));
                    let (u, v) = point(tf, (f64::from(b.right()), f64::from(b.top())));
                    out.push([x, y, u, v]);
                }
                _ => panic!("unexpected non-vector data"),
            }
        }
    }
    let mut out = Vec::new();
    visit(svg.tree.root(), svg.to_mm(), &mut out);
    out
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.00002, "{a} vs {b}");
}

#[test]
fn tag_tree_and_orange_dot_follow_shifted_view_box() {
    assert_eq!(
        parse(PINE.as_bytes(), None).unwrap().size,
        (20_000_000, 20_000_000)
    );
    let shifted = PINE
        .replace("10 20 200 200", "-290 -280 200 200")
        .replace(
            "<circle cx=\"110\"",
            "<g transform=\"translate(-300 -300)\"><circle cx=\"110\"",
        )
        .replace("</svg>", "</g></svg>");
    for xml in [PINE, &shifted] {
        let svg = parse(xml.as_bytes(), SQUARE).unwrap();
        let boxes = bounds(&svg);
        for ([x, y, u, v], a, b) in [
            (boxes[0], 27.5, 54.5),
            (*boxes.last().unwrap(), 33.625, 60.625),
        ] {
            near(15. + (x + u) / 2., a);
            near(42. + (y + v) / 2., b);
        }
        let mut doc = Document::new();
        let id = svg.embed(&mut doc).unwrap();
        let form = doc.get_object(id).unwrap().as_stream().unwrap();
        let bbox = form.dict.get(b"BBox").unwrap().as_array().unwrap();
        assert_eq!(bbox[2].as_float_f64().unwrap(), 25.);
        let ops = lopdf::content::Content::decode(&form.content)
            .unwrap()
            .operations;
        assert!(ops.iter().any(|op| op.operator == "c"));
        assert_eq!(ops.iter().filter(|op| op.operator == "f").count(), 4);
        assert!(ops[0].operands[3].as_float_f64().unwrap() < 0.);
    }
}

#[test]
fn viewport_override_precedes_meet_slice_and_none_fitting() {
    for (mode, expected) in [
        ("xMidYMid meet", [0., 6.25, 25., 18.75]),
        ("xMinYMax meet", [0., 0., 25., 12.5]),
        ("none", [0., 0., 25., 25.]),
        ("xMaxYMin slice", [-25., 0., 25., 25.]),
    ] {
        let xml = format!(
            r#"<svg width="100%" height="50%" viewBox="10 30 200 100" preserveAspectRatio="{mode}"><rect x="10" y="30" width="200" height="100"/></svg>"#
        );
        assert!(parse(xml.as_bytes(), None).is_err());
        let svg = parse(xml.as_bytes(), SQUARE).unwrap();
        for (a, b) in bounds(&svg)[0].into_iter().zip(expected) {
            near(a, b);
        }
    }
    let abs = parse(
        br#"<svg width="1in" height="36pt"><rect width="96" height="48"/></svg>"#,
        None,
    )
    .unwrap();
    assert_eq!(abs.size, (25_400_000, 12_700_000));
    assert_eq!(abs.tree.size().width(), 96.);
    for xml in [
        r#"<svg width="10px" height="10px"/>"#,
        r#"<svg viewBox="0 0 5 8"/>"#,
    ] {
        assert!(parse(xml.as_bytes(), None).is_err());
    }
}

#[test]
fn vector_styles_clip_and_opacity_survive_both_exports() {
    let xml = br##"<svg viewBox="0 0 100 100">
        <defs><clipPath id="cut" transform="translate(1 2)">
            <path clip-rule="evenodd" d="M0 0H70V80H0Z M10 10H30V20H10Z"/>
        </clipPath></defs>
        <g clip-path="url(#cut)" opacity=".5" transform="rotate(2)">
            <path d="M2 3 Q5 11 10 6 L3 4 Z" style="fill:#fff;fill-rule:evenodd;stroke:red;stroke-opacity:.4;stroke-width:2;stroke-linejoin:round;stroke-dasharray:2 3"/>
            <circle cx="12" cy="12" r="5"/>
        </g>
    </svg>"##;
    let svg = parse(xml, SQUARE).unwrap();
    let combined = format!(
        r#"<svg xmlns="{SVG_NS}">{}{}</svg>"#,
        svg.fragment(1),
        svg.fragment(2),
        SVG_NS = "http://www.w3.org/2000/svg"
    );
    roxmltree::Document::parse(&combined).unwrap();
    assert!(
        combined.contains("url(#pfsvg1_cut)") && combined.contains("url(#pfsvg2_cut)"),
        "{combined}"
    );
    let mut doc = Document::new();
    let root = svg.embed(&mut doc).unwrap();
    let form = doc.get_object(root).unwrap().as_stream().unwrap();
    let ops = std::str::from_utf8(&form.content).unwrap();
    assert!(ops.contains("W* n") && ops.contains(" Do"), "{ops}");
    let resources = form.dict.get(b"Resources").unwrap().as_dict().unwrap();
    let rgb = resources
        .get(b"ColorSpace")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"RGB")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(rgb[0].as_name().unwrap(), b"ICCBased");
    let states = resources.get(b"ExtGState").unwrap().as_dict().unwrap();
    let alpha = states
        .get(b"A0")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"ca")
        .unwrap()
        .as_float_f64()
        .unwrap();
    near(alpha, 0.5);
    let child = resources
        .get(b"XObject")
        .unwrap()
        .as_dict()
        .unwrap()
        .get_deref(b"F0", &doc)
        .unwrap()
        .as_stream()
        .unwrap();
    let ops = std::str::from_utf8(&child.content).unwrap();
    for token in [" c\n", "B*", "2 w", "1 j", "] 0 d", "/RGB CS"] {
        assert!(ops.contains(token), "{token} in {ops}");
    }
}

#[test]
fn overlapping_clips_use_a_vector_alpha_union() {
    let xml = br##"<svg><clipPath id="u"><circle r="5"/><rect width="20" height="2"/></clipPath>
        <path d="M1 1 L2 3 5 6Z" clip-path="url(#u)"/></svg>"##;
    let mut doc = Document::new();
    let form = parse(xml, SQUARE).unwrap().embed(&mut doc).unwrap();
    let r = doc
        .get_object(form)
        .unwrap()
        .as_stream()
        .unwrap()
        .dict
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap();
    let mask = r
        .get(b"ExtGState")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"A0")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"SMask")
        .unwrap()
        .as_dict()
        .unwrap();
    assert_eq!(mask.get(b"S").and_then(Object::as_name).unwrap(), b"Alpha");
    let clip = mask.get_deref(b"G", &doc).unwrap().as_stream().unwrap();
    let ops = std::str::from_utf8(&clip.content).unwrap();
    assert_eq!(ops.matches("f\n").count(), 2);
}

#[test]
fn refuses_unsafe_and_unrepresentable_data_before_loading_resources() {
    for xml in [
        r#"<!DOCTYPE svg [<!ENTITY x SYSTEM "file:///not-read">]><svg>&x;</svg>"#,
        r#"<?xml-stylesheet href="file:///no"?><svg/>"#,
        r#"<svg><script/></svg>"#,
        r#"<svg onload="noop()"/>"#,
        r#"<svg><image href="x"/></svg>"#,
        r#"<svg><use href="other.svg"/></svg>"#,
        r#"<svg><text>label</text></svg>"#,
        r#"<svg><path d="M1 0B1 4"/></svg>"#,
        r#"<svg><path d="M0 0A1e-20 10 0 0 1 1 2"/></svg>"#,
        r#"<svg><path d="M0 0 L1e75 2"/></svg>"#,
        r#"<svg preserveAspectRatio="xMinYMin meet ignored"/>"#,
        r#"<svg viewBox="0 0 1e-80 10"/>"#,
        r#"<svg fill="url(https://invalid.test/a)"/>"#,
        r#"<svg style="fill:url(file:///no)"/>"#,
        r#"<svg><g clip-path="url(#missing)"/></svg>"#,
        r#"<svg><clipPath id="a" clip-path="url(#a)"><circle r="4"/></clipPath></svg>"#,
        r#"<svg><g opacity="1.5"/></svg>"#,
        r#"<svg><g transform="scale(0)"/></svg>"#,
        r#"<svg viewBox="1 2 0 3"/>"#,
        r#"<svg><g id="a"/><g id="a"/></svg>"#,
    ] {
        assert!(parse(xml.as_bytes(), SQUARE).is_err(), "{xml}");
    }
    let deep = format!("<svg>{}{}</svg>", "<g>".repeat(55), "</g>".repeat(55));
    assert!(parse(deep.as_bytes(), SQUARE).is_err());
}
