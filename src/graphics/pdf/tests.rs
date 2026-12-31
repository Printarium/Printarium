use super::*;
use crate::ir::Appearance;

fn fixture(edit: impl FnOnce(&mut Document, &mut Dictionary, &mut Dictionary)) -> Vec<u8> {
    let mut file = Document::with_version("1.7");
    let pages = file.new_object_id();
    let stream = file.add_object(Stream::new(
        Dictionary::new(),
        b"q\n10 20 72 36 re f\nQ".to_vec(),
    ));
    let mut page = dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>stream};
    let mut tree = dictionary! {"Type"=>"Pages","MediaBox"=>array([10.,10.,90.,56.]),"Count"=>1};
    edit(&mut file, &mut page, &mut tree);
    let id = file.add_object(page);
    if !tree.has(b"Kids") {
        tree.set("Kids", vec![id.into()]);
    } else {
        tree.get_mut(b"Kids")
            .unwrap()
            .as_array_mut()
            .unwrap()
            .push(id.into());
    }
    file.set_object(pages, tree);
    let catalog = file.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    file.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    file.save_to(&mut bytes).unwrap();
    bytes
}

fn embed(pdf: &Pdf) -> (Document, ObjectId) {
    let mut file = Document::with_version("1.7");
    let pages = file.new_object_id();
    let content = file.add_object(Stream::new(
        Dictionary::new(),
        b"q 2.834645669 0 0 2.834645669 0 0 cm /Art Do Q".to_vec(),
    ));
    let form = pdf.embed(&mut file).unwrap();
    let page = file.add_object(dictionary! {
        "Type"=>"Page","Parent"=>pages,"Contents"=>content,
        "MediaBox"=>array([0.,0.,612.,792.]),
        "Resources"=>dictionary!{"XObject"=>dictionary!{"Art"=>form}},
    });
    file.set_object(
        pages,
        dictionary! {"Type"=>"Pages","Kids"=>vec![page.into()],"Count"=>1},
    );
    let catalog = file.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    file.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    file.save_to(&mut bytes).unwrap();
    let file = Document::load_mem(&bytes).unwrap();
    assert_eq!(file.get_pages().len(), 1);
    (file, form)
}

#[test]
fn worker_layout_must_match_both_raw_and_visible_page_sizes() {
    let bytes = fixture(|_, page, _| {
        page.set("MediaBox", array([0., 0., 144., 72.]));
        page.set("CropBox", array([0., 0., 72., 72.]));
    });
    let crop = (25_400_000, 25_400_000);
    let media = (50_800_000, 25_400_000);
    assert_eq!(single(&bytes, None).unwrap().boxes.size, crop);
    for (size, reason) in [(crop, "metrics"), (media, "effective page box")] {
        let error = single(&bytes, Some(size)).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn one_based_selection_inherited_boxes_rotation_and_user_unit() {
    for (rotate, lower_left, upper_right) in [
        (0, (0., 0.), (50.8, 25.4)),
        (90, (0., 50.8), (25.4, 0.)),
        (180, (50.8, 25.4), (0., 0.)),
        (-90, (25.4, 0.), (0., 50.8)),
    ] {
        let bytes = fixture(|doc, page, tree| {
            let first = doc.add_object(
                dictionary! {"Type"=>"Page","Parent"=>page.get(b"Parent").unwrap().clone()},
            );
            tree.set("Kids", vec![first.into()]);
            tree.set("Count", 2);
            tree.set("Rotate", rotate);
            tree.set("CropBox", doc.add_object(array([-50., 20., 82., 110.])));
            page.set("UserUnit", 2);
            page.set(
                "Group",
                dictionary! {"S"=>"Transparency","I"=>true,"CS"=>"DeviceCMYK"},
            );
        });
        assert!(single(&bytes, None).unwrap_err().contains("multipage"));
        let source = Source::load(&bytes).unwrap();
        assert_eq!(source.len(), 2);
        assert!(source.page(NonZeroUsize::new(3).unwrap(), None).is_err());
        let pdf = source.page(NonZeroUsize::new(2).unwrap(), None).unwrap();
        assert_eq!(
            pdf.boxes.size,
            if rotate % 180 == 0 {
                (50_800_000, 25_400_000)
            } else {
                (25_400_000, 50_800_000)
            }
        );
        let (doc, id) = embed(&pdf);
        let stream = doc.get_object(id).unwrap().as_stream().unwrap();
        assert_eq!(
            stream.dict.get(b"Subtype").unwrap().as_name().unwrap(),
            b"Form"
        );
        assert!(
            stream
                .dict
                .get(b"Group")
                .unwrap()
                .as_dict()
                .unwrap()
                .get(b"I")
                .unwrap()
                .as_bool()
                .unwrap()
        );
        assert_eq!(
            numbers(&doc, stream.dict.get(b"BBox").unwrap()).unwrap(),
            [10., 20., 82., 56.]
        );
        let matrix = numbers(&doc, stream.dict.get(b"Matrix").unwrap()).unwrap();
        for (point, (x, y)) in [((10., 20.), lower_left), ((82., 56.), upper_right)] {
            let (u, v) = crate::graphics::point(matrix, point);
            assert!((u - x).abs() < 1e-9 && (v - y).abs() < 1e-9);
        }
    }
}

#[test]
fn page_metrics_and_placement_share_the_rotated_trim_origin() {
    let bytes = fixture(|_, page, tree| {
        tree.set("Rotate", 90);
        tree.set("CropBox", array([20., 10., 90., 55.]));
        page.set("UserUnit", 2);
        page.set("TrimBox", array([26., 14., 80., 50.]));
        page.set("BleedBox", array([24., 12., 84., 53.]));
    });
    let source = Source::load(&bytes).unwrap();
    let boxes = source.boxes(NonZeroUsize::MIN).unwrap();
    let point = |x: f64, y: f64| {
        let nm = |pt: f64| (pt * 25_400_000. / 36.).round_ties_even() as i64;
        (nm(x), nm(y))
    };
    assert_eq!(boxes.size, point(36., 54.));
    assert_eq!(boxes.bounds, (point(-4., -10.), point(41., 60.)));
    assert_eq!(boxes.bleed, (point(-2., -4.), point(39., 56.)));
    let pdf = source.page(NonZeroUsize::MIN, None).unwrap();
    assert_eq!(pdf.boxes, boxes);
    let matrix = numbers(&source.doc, pdf.stream.dict.get(b"Matrix").unwrap()).unwrap();
    let (x, y) = crate::graphics::point(matrix, (80., 14.));
    assert!(x.abs() < 1e-10 && y.abs() < 1e-10);
}

#[test]
fn page_geometry_does_not_resolve_unselected_content() {
    let dir = tempfile::tempdir().unwrap();
    let file = std::path::Path::new("book.pdf");
    let path = dir.path().join(file);
    let bytes = fixture(|doc, page, tree| {
        let other = doc.add_object(dictionary! {
            "Type"=>"Page","Parent"=>page.get(b"Parent").unwrap().clone(),
            "Annots"=>vec![Object::from(dictionary!{"Subtype"=>"Stamp"})]
        });
        tree.set("Kids", vec![other.into()]);
        tree.set("Count", 2);
    });
    std::fs::write(&path, bytes).unwrap();
    let mut assets = crate::graphics::Resources::new(dir.path()).unwrap();
    let pages = assets.pages(file).unwrap();
    assert_eq!(pages.len(), 2);
    std::fs::write(&path, b"changed").unwrap();
    let boxes = assets.page_boxes(&pages[0]).unwrap();
    assert_eq!(assets.page_boxes(&pages[1]).unwrap(), boxes);
    assert!(assets.get(&pages[0]).is_err());
    assert!(assets.resolve(&pages[1]).is_ok());
    assert!(
        assets
            .resolve(&pages[0])
            .err()
            .unwrap()
            .contains("annotations")
    );
    assert!(assets.pages(file).is_ok());
}

#[test]
fn book_pages_share_a_document_beyond_the_graphic_limit() {
    use crate::graphics::{Content, Resources};
    let dir = tempfile::tempdir().unwrap();
    let file = std::path::Path::new("book.pdf");
    let bytes = fixture(|doc, page, tree| {
        let mut children = Vec::new();
        for _ in 0..512 {
            children.push(Object::Reference(doc.add_object(page.clone())));
        }
        tree.set("Kids", children);
        tree.set("Count", 513);
    });
    std::fs::write(dir.path().join(file), bytes).unwrap();
    let mut assets = Resources::new(dir.path()).unwrap();
    let pages = assets.pages(file).unwrap();
    assert_eq!(pages.len(), 513);
    let mut shared = None;
    for page in pages {
        let Content::Pdf(pdf) = &assets.resolve(&page).unwrap().content else {
            unreachable!()
        };
        assert!(Arc::ptr_eq(
            &pdf.doc,
            shared.get_or_insert_with(|| pdf.doc.clone())
        ));
    }
}

#[test]
fn rejects_active_or_ambiguous_input_and_invalid_page_geometry() {
    for (key, value) in [
        (
            "AA",
            Object::Dictionary(dictionary! {"O"=>dictionary!{"S"=>"JavaScript"}}),
        ),
        (
            "A",
            Object::Dictionary(dictionary! {"S"=>"Launch","F"=>Object::string_literal("secret")}),
        ),
        ("Rotate", 45.into()),
        (
            "Annots",
            Object::Array(vec![dictionary! {"Subtype"=>"Stamp"}.into()]),
        ),
        ("UserUnit", 0.into()),
        ("CropBox", array([91., 10., 100., 56.])),
        ("TrimBox", array([20., 12., 20., 50.])),
        ("BleedBox", array([12., 12., 80., 48.])),
    ] {
        let bytes = fixture(|_, page, _| page.set(key, value));
        assert!(single(&bytes, None).is_err(), "{key}");
    }
    let bytes = fixture(|d, p, _| {
        let stream = d.add_object(Stream::new(
            dictionary! {"F"=>Object::string_literal("other.pdf")},
            vec![],
        ));
        p.set("Contents", stream);
    });
    assert!(single(&bytes, None).unwrap_err().contains("external file"));
    let bytes = fixture(|_, _, _| {});
    assert!(single(&bytes, Some((1, 2))).is_err());
    assert!(single(b"not a PDF", None).is_err());
}

#[test]
fn only_selected_fonts_need_embedding_even_inside_a_form() {
    for used in [true, false] {
        let bytes = fixture(|d, p, _| {
            let font = d.add_object(
                dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"},
            );
            let inner = d.add_object(Stream::new(
                dictionary! {
                    "Subtype"=>"Form","BBox"=>array([0.,0.,10.,10.]),
                    "Resources"=>dictionary!{"Font"=>dictionary!{"F"=>font}}
                },
                if used {
                    b"BT /F 10 Tf (sample) Tj ET".to_vec()
                } else {
                    b"q Q".to_vec()
                },
            ));
            p.set(
                "Resources",
                dictionary! {"XObject"=>dictionary!{"Inner"=>inner}},
            );
            p.set(
                "Contents",
                d.add_object(Stream::new(Dictionary::new(), b"/Inner Do".to_vec())),
            );
        });
        match single(&bytes, None) {
            Ok(_) => assert!(!used),
            Err(e) => assert!(used && e.contains("not embedded"), "{e}"),
        }
    }
}

#[test]
fn keeps_ordered_joint_colorants_and_verifies_the_full_linear_response() {
    let bytes = fixture(|d, p, _| {
        let rgb = crate::graphics::srgb(d).unwrap();
        let lab = Object::Array(vec![
            "Lab".into(),
            dictionary! {"WhitePoint"=>array([0.9642,1.,0.8249])}.into(),
        ]);
        let spot = |name: &str, space: Object, from, to, n: f64| {
            let function = dictionary! {
                "FunctionType" => 2, "Domain" => array([0., 1.]),
                "C0" => array::<3>(from), "C1" => array::<3>(to), "N" => n
            };
            Object::Array(vec![
                "Separation".into(),
                name.into(),
                space,
                function.into(),
            ])
        };
        let transform = d.add_object(Stream::new(
            dictionary! {
                "FunctionType" => 4, "Domain" => array([0.,1.,0.,1.]),
                "Range" => array([0.,1.,0.,1.,0.,1.,0.,1.])
            },
            b"{0 0}".to_vec(),
        ));
        let names = Object::Array(vec!["B".into(), "A".into()]);
        let cs = d.add_object(dictionary! {
            "Warm" => spot("Warm",lab,[100.,0.,0.],[60.,35.,43.],1.),
            "Red" => spot("Red",rgb.clone(),[1.;3],[1.,0.,0.],1.),
            "Curve" => spot("Curve",rgb,[1.;3],[1.,0.,0.],2.),
            "Unknown" => spot("Unknown","DeviceRGB".into(),[1.;3],[0.;3],1.),
            "Joint" => vec!["DeviceN".into(),names,"DeviceCMYK".into(),transform.into()]
        });
        p.set("Resources", dictionary! {"ColorSpace"=>cs});
        p.set(
            "Contents",
            d.add_object(Stream::new(
                Dictionary::new(),
                b"/Joint cs 0.2 0.8 scn".to_vec(),
            )),
        );
    });
    let pdf = single(&bytes, None).unwrap();
    assert_eq!(
        pdf.spots[0].alternate,
        Some(Appearance::Lab([60., 35., 43.]))
    );
    assert_eq!(pdf.spots[1].alternate, Some(Appearance::Rgb([255, 0, 0])));
    assert!(pdf.spots[2..].iter().all(|i| i.alternate.is_none()));
    assert_eq!(pdf.spots[4].name, "B");
    assert_eq!(pdf.spots[5].name, "A");
    let (doc, id) = embed(&pdf);
    let stream = doc.get_object(id).unwrap().as_stream().unwrap();
    let spaces = stream
        .dict
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get_deref(b"ColorSpace", &doc)
        .unwrap()
        .as_dict()
        .unwrap();
    let joint = spaces.get(b"Joint").unwrap().as_array().unwrap();
    assert_eq!(
        resolve(&doc, &joint[3])
            .unwrap()
            .as_stream()
            .unwrap()
            .content,
        b"{0 0}"
    );
}

#[cfg(feature = "typeset")]
#[test]
fn fixed_title_round_trips_its_ink_fonts_and_black_text() {
    let file = "title.typ".to_owned();
    let size = Some((58_000_000, 20_000_000));
    let job = crate::typeset_job::Job {
        inputs: [(
            file.clone(),
            include_bytes!("../../../tests/fixtures/carton/title.typ").to_vec(),
        )]
        .into(),
        file,
        size,
        params: [
            ("name".into(), "PINE".into()),
            ("pieces".into(), "24".into()),
        ]
        .into(),
    };
    let out = crate::typeset::layout(&job).unwrap();
    let pdf = single(&out.pdf, size).unwrap();
    assert_eq!(Some(pdf.boxes.size), size);
    assert_eq!(
        pdf.spots,
        [Ink {
            name: "Pine Green".into(),
            alternate: Some(Appearance::Rgb([21, 84, 68]))
        }]
    );
    let (doc, id) = embed(&pdf);
    let stream = doc.get_object(id).unwrap().as_stream().unwrap();
    let text = String::from_utf8_lossy(&stream.content);
    assert!(text.contains("0 0 0 1 k") && text.contains("1 scn"));
    let mut bytes = Vec::new();
    let mut doc = doc;
    doc.save_to(&mut bytes).unwrap();
    assert_eq!(single(&bytes, None).unwrap().spots, pdf.spots);
}
