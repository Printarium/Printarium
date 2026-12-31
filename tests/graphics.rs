use printarium::graphics::{Content, Resources, point};
use printarium::ir::{Art, Artwork, Cover, Graphic, Layer};
use printarium::{eval, loader, topology};
use std::{fs, path::Path, sync::Arc};

#[test]
fn removed_pdf_function_is_rejected_before_loading_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let entry = tmp.path().join("main.pf");
    fs::write(
        &entry,
        r#"unused = art.pdf("absent.pdf", page = 0)
emit []"#,
    )
    .unwrap();
    let program = loader::load(&entry, None).unwrap();
    let error = eval::evaluate(&program).unwrap_err().to_string();
    assert!(
        error.contains("unknown standard function art.pdf"),
        "{error}"
    );
}

#[test]
fn unsupported_finish_is_rejected_before_opening_any_graphic() {
    let tmp = tempfile::tempdir().unwrap();
    let mut assets = Resources::new(tmp.path()).unwrap();
    let layer = |art| {
        Arc::new(Layer::Resource(Arc::new(Graphic {
            file: "unread".into(),
            art,
            size: None,
        })))
    };
    for art in [
        Art::Pdf {
            page: std::num::NonZeroUsize::MIN,
        },
        Art::Typst {
            params: vec![],
            inputs: vec![],
        },
    ] {
        let artwork = Artwork {
            layers: vec![layer(Art::Svg)],
            covers: vec![Cover {
                recipe: "foil".into(),
                layers: vec![layer(art)],
                ..Default::default()
            }],
        };
        let error = assets.inspect(&artwork).unwrap_err();
        assert!(error.contains("finish mask"), "{error}");
        assert_eq!(assets.paths().count(), 0);
    }
}

#[test]
fn viewport_and_reverse_share_a_physical_frame() {
    let p = loader::load(
        Path::new("tests/fixtures/tag/tag.pf"),
        Some(Path::new("tests/fixtures")),
    )
    .unwrap();
    let mut job = eval::prepare(&p).unwrap();
    assert_eq!(job.resources.paths().count(), 0);
    let sheet = &job.design[0];
    let report = job.resources.inspect(&sheet.front).unwrap();
    let tree = &report.placements[0];
    let m = serde_json::from_value(tree["matrix_mm"].clone()).unwrap();
    assert_eq!(point(m, (12.5, 12.5)), (27.5, 54.5));
    assert_eq!(point(m, (18.625, 18.625)), (33.625, 60.625));
    assert_eq!(job.resources.paths().count(), 1);
    let top = topology::resolve(sheet).unwrap();
    let back = printarium::graphics::reflection(top.bounds);
    assert_eq!(point(back, (12., 80.)), (43., 80.));
    assert_eq!(point(back, (43., 80.)), (12., 80.));
}

#[test]
fn natural_svg_size_affects_material_and_is_snapshotted() {
    let tmp = tempfile::tempdir().unwrap();
    let copy = |name: &str, data: &str| fs::write(tmp.path().join(name), data).unwrap();
    copy("tree.svg", include_str!("fixtures/carton/pine.svg"));
    copy("geometry.pf", include_str!("fixtures/geometry.pf"));
    copy(
        "main.pf",
        r#"import geometry as g

tree = art.svg("tree.svg")

emit [part(form.fold([g.rect(0mm,0mm,tree.width,tree.height)]),

front = [tree.layer])]"#,
    );
    let p = loader::load(&tmp.path().join("main.pf"), None).unwrap();
    let mut job = eval::prepare(&p).unwrap();
    assert_eq!(
        topology::resolve(&job.design[0]).unwrap().bounds,
        ((0, 0), (20_000_000, 20_000_000))
    );
    copy("tree.svg", "invalid");
    job.resources.inspect(&job.design[0].front).unwrap();
    assert!(eval::prepare(&p).is_err());
}

#[test]
fn effective_ppi_per_placement_across_formats_sizes_and_transforms() {
    let tmp = tempfile::tempdir().unwrap();
    let mut assets = Resources::new(tmp.path()).unwrap();
    let pixels = image::RgbImage::new(60, 30);
    for file in ["photo.png", "photo.jpg"] {
        pixels.save(tmp.path().join(file)).unwrap();
        // At 2.54 mm wide, the source has 600 ppi horizontally. Stretching it
        // to a square halves its vertical density before any layer transform.
        for (height, vertical) in [(1_270_000, 600.), (2_540_000, 300.)] {
            let g = Arc::new(Graphic {
                file: file.into(),
                art: Art::Raster,
                size: Some((2_540_000, height)),
            });
            let img = Arc::new(Layer::Resource(g.clone()));
            let cases = [
                ((1., 0., 0., 1., 0, 0), vertical),
                ((-1., 0., 0., 1., 0, 0), vertical),
                ((0., -2., 2., 0., 50_000_000, -80_000_000), vertical / 2.),
                ((2., 0., 0., 1., 0, 0), 300.),
                ((1., 0., 0., 2., 0, 0), vertical / 2.),
                // Normalize the y scale before applying a unit shear.
                (
                    (1., 0., vertical / 600., vertical / 600., 0, 0),
                    1200. / (1. + 5_f64.sqrt()),
                ),
            ];
            let layers = cases
                .iter()
                .map(|&(matrix, _)| Arc::new(Layer::Transform(matrix, img.clone())))
                .collect();
            let info = assets
                .inspect(&Artwork {
                    layers,
                    covers: vec![],
                })
                .unwrap();
            assert_eq!(info.placements.len(), cases.len());
            for ((matrix, ppi), placement) in cases.into_iter().zip(info.placements) {
                let measured = placement["minimum_ppi"].as_f64().unwrap();
                assert!(
                    (measured - ppi).abs() < 1e-8,
                    "{file} {height} nm, transform {matrix:?}: {measured} vs {ppi}"
                );
            }
            assert!(matches!(
                assets.get(&g).unwrap().content,
                Content::Raster(_)
            ));
        }
    }
    assert_eq!(assets.paths().count(), 2);
}

#[cfg(feature = "typeset")]
#[test]
fn shared_ink_must_agree_with_title() {
    let p = loader::load(
        Path::new("tests/fixtures/carton/flat.pf"),
        Some(Path::new("tests/fixtures")),
    )
    .unwrap();
    let resources = Resources::new(&p.root)
        .unwrap()
        .with_typesetter(env!("CARGO_BIN_EXE_prtm").into());
    let mut job = eval::prepare_with(&p, resources, None, &Default::default()).unwrap();
    let front = &job.design[0].front;
    let info = job.resources.inspect(front).unwrap();
    assert!(info.inks.iter().any(|v| v == "Pine Green"));
    let mut changed = front.clone();
    let layer = changed.layers.pop().unwrap();
    let Layer::Fill { region, .. } = layer.as_ref() else {
        panic!()
    };
    use printarium::ir::{Appearance, Color, Ink};
    changed.layers.push(Arc::new(Layer::Fill {
        region: region.clone(),
        overprint: false,
        color: Color::Tints(vec![(
            Ink {
                name: "Pine Green".into(),
                alternate: Some(Appearance::Rgb([0, 0, 0])),
            },
            1.,
        )]),
    }));
    assert!(
        job.resources
            .inspect(&changed)
            .unwrap_err()
            .contains("Pine Green")
    );
}
