//! Faithful SVG export for layers whose color and geometry have SVG equivalents.
use crate::graphics::{Content, IDENTITY, Resources, Transform, compose, matrix, mm};
use crate::ir::{Appearance, Color, Graphic, Layer, Path, Point, Region, Segment};
use base64::{Engine, engine::general_purpose::STANDARD};
use num_bigint::BigInt;
use std::{collections::HashMap, fmt::Write, sync::Arc};

const MAX_BYTES: usize = 256 * 1024 * 1024;

pub fn export(
    layers: &[Arc<Layer>],
    resources: &Resources,
    bounds: [f64; 4],
) -> Result<Vec<u8>, String> {
    let [xmin, ymin, xmax, ymax] = bounds;
    let (w, h) = (xmax - xmin, ymax - ymin);
    if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
        return Err("invalid SVG artwork bounds".into());
    }
    let mut writer = Writer {
        xml: format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{w}mm" height="{h}mm" viewBox="0 0 {w} {h}" color-interpolation="sRGB"><g transform="matrix(1 0 0 -1 {} {ymax})">"#,
            -xmin
        ),
        resources,
        embedded: HashMap::new(),
        count: 0,
    };
    for layer in layers {
        writer.layer(layer, IDENTITY, 0)?;
    }
    writer.xml.push_str("</g></svg>");
    check_size(writer.xml.len())?;
    Ok(writer.xml.into_bytes())
}

fn check_size(length: usize) -> Result<(), String> {
    if length > MAX_BYTES {
        return Err("SVG output exceeds 256 MiB".into());
    }
    Ok(())
}

struct Writer<'a> {
    xml: String,
    resources: &'a Resources,
    embedded: HashMap<&'a Graphic, usize>,
    count: usize,
}

impl<'a> Writer<'a> {
    fn layer(&mut self, layer: &'a Layer, parent: Transform, depth: usize) -> Result<(), String> {
        self.count += 1;
        if self.count > 100_000 || depth > 128 {
            return Err("SVG output exceeds the layer budget".into());
        }
        match layer {
            Layer::Fill {
                region,
                color,
                overprint,
            } => {
                let fill = rgb(color, *overprint)?;
                write!(self.xml, r#"<path fill="{fill}" fill-rule="evenodd" d=""#).unwrap();
                self.region(region)?;
                self.xml.push_str("\"/>");
            }
            Layer::Stroke {
                path,
                color,
                width,
                overprint,
            } => {
                let stroke = rgb(color, *overprint)?;
                if *width <= 0 {
                    return Err("SVG stroke width must be positive".into());
                }
                let w = *width as f64 / 1e6;
                write!(self.xml,r#"<path fill="none" stroke="{stroke}" stroke-width="{w}" stroke-linecap="butt" stroke-linejoin="round" d=""#).unwrap();
                self.path(path)?;
                self.xml.push_str("\"/>");
            }
            Layer::Group { layers, opacity } => {
                if !(0.0..=1.).contains(opacity) {
                    return Err("invalid SVG group opacity".into());
                }
                write!(self.xml, r#"<g opacity="{opacity}">"#).unwrap();
                for child in layers {
                    self.layer(child, parent, depth + 1)?;
                }
                self.xml.push_str("</g>");
            }
            Layer::Bleed { layer, .. } => self.layer(layer, parent, depth + 1)?,
            Layer::Transform(m, child) => {
                let local = matrix(*m);
                let [a, b, c, d, x, y] = local;
                write!(
                    self.xml,
                    r#"<g transform="matrix({a} {b} {c} {d} {x} {y})">"#
                )
                .unwrap();
                self.layer(child, compose(parent, local)?, depth + 1)?;
                self.xml.push_str("</g>");
            }
            Layer::Clip(region, child) => {
                let id = self.count;
                write!(self.xml,r#"<defs><clipPath id="clip{id}" clipPathUnits="userSpaceOnUse"><path clip-rule="evenodd" d=""#).unwrap();
                self.region(region)?;
                write!(
                    self.xml,
                    r#""/></clipPath></defs><g clip-path="url(#clip{id})">"#
                )
                .unwrap();
                self.layer(child, parent, depth + 1)?;
                self.xml.push_str("</g>");
            }
            Layer::Resource(graphic) => self
                .resource(graphic)
                .map_err(|e| format!("SVG export failed for {}: {e}", graphic.file.display()))?,
        }
        check_size(self.xml.len())
    }

    fn region(&mut self, region: &Region) -> Result<(), String> {
        for path in region {
            self.path(path)?;
        }
        Ok(())
    }

    fn path(&mut self, path: &Path) -> Result<(), String> {
        let (x, y) = mm(path.start);
        write!(self.xml, "M{x} {y}").unwrap();
        let mut start = path.start;
        for seg in &path.segments {
            let (x, y) = mm(seg.end());
            match *seg {
                Segment::Line(_) => write!(self.xml, "L{x} {y}").unwrap(),
                Segment::Cubic(a, b, _) => {
                    let (ax, ay) = mm(a);
                    let (bx, by) = mm(b);
                    write!(self.xml, "C{ax} {ay} {bx} {by} {x} {y}").unwrap();
                }
                Segment::Arc { center, to, ccw } => arc(&mut self.xml, start, center, to, ccw)?,
            }
            start = seg.end();
            check_size(self.xml.len())?;
        }
        if path.closed {
            self.xml.push('Z');
        }
        Ok(())
    }

    fn resource(&mut self, graphic: &'a Graphic) -> Result<(), String> {
        // Keep one copy per decoded graphic, including its own color and
        // viewport. Placement transforms stay outside this definition.
        if let Some(id) = self.embedded.get(graphic) {
            write!(self.xml, r##"<use xlink:href="#asset{id}"/>"##).unwrap();
            return Ok(());
        }
        let id = self.embedded.len();
        self.embedded.insert(graphic, id);
        write!(self.xml, r#"<g id="asset{id}">"#).unwrap();
        match &self.resources.get(graphic)?.content {
            Content::Svg(svg) => self.xml.push_str(&svg.fragment(id)),
            Content::Raster(img) => {
                let png = img.srgb_png()?;
                let (w, h) = mm(img.size);
                write!(self.xml,r#"<image width="{w}" height="{h}" preserveAspectRatio="none" transform="matrix(1 0 0 -1 0 {h})" xlink:href="data:image/png;base64,"#).unwrap();
                check_size(self.xml.len() + png.len().div_ceil(3) * 4)?;
                STANDARD.encode_string(png, &mut self.xml);
                self.xml.push_str("\"/>");
            }
            Content::Pdf(_) => return Err(
                "SVG export cannot guarantee matching colors and outlines for PDF or Typst content"
                    .into(),
            ),
        }
        self.xml.push_str("</g>");
        Ok(())
    }
}

fn rgb(color: &Color, overprint: bool) -> Result<String, String> {
    if overprint {
        return Err("SVG cannot preserve overprint".into());
    }
    match color {
        Color::Appearance(Appearance::Rgb([r, g, b])) => Ok(format!("#{r:02X}{g:02X}{b:02X}")),
        Color::Appearance(Appearance::Lab(_)) => Err("SVG cannot preserve Lab colors".into()),
        Color::Tints(_) => Err("SVG cannot preserve separations, spot colors or knockouts".into()),
    }
}

fn arc(out: &mut String, start: Point, center: Point, end: Point, ccw: bool) -> Result<(), String> {
    // Decide the large-arc flag before converting integer coordinates to mm.
    // The outer Y reflection makes a positive SVG sweep counterclockwise.
    let offset = |p: Point| {
        (
            i128::from(p.0) - i128::from(center.0),
            i128::from(p.1) - i128::from(center.1),
        )
    };
    let (ax, ay) = offset(start);
    let (bx, by) = offset(end);
    let norm = |u: i128, v: i128| BigInt::from(u) * u + BigInt::from(v) * v;
    if start == center || norm(ax, ay) != norm(bx, by) {
        return Err("SVG arc radii differ or are zero".into());
    }
    let r = libm::hypot(ax as f64, ay as f64) / 1e6;
    let sweep = u8::from(ccw);
    if start == end {
        // SVG omits an arc whose endpoints coincide. Emit two semicircles.
        let opp = |c: i64, v: i128| (i128::from(c) - v) as f64 / 1e6;
        let (x, y) = (opp(center.0, ax), opp(center.1, ay));
        write!(out, "A{r} {r} 0 0 {sweep} {x} {y}").unwrap();
    }
    let cross = BigInt::from(ax) * by - BigInt::from(ay) * bx;
    let large = u8::from(if ccw {
        cross < BigInt::ZERO
    } else {
        cross > BigInt::ZERO
    });
    let (x, y) = mm(end);
    write!(out, "A{r} {r} 0 {large} {sweep} {x} {y}").unwrap();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Art, Ink};
    use std::fs;
    const MM: i64 = 1_000_000;
    const PAGE: [f64; 4] = [-2., -1., 42., 31.];

    fn circle(r: i64) -> Arc<Path> {
        Arc::new(Path {
            start: (r, 0),
            segments: vec![Segment::Arc {
                center: (0, 0),
                to: (r, 0),
                ccw: true,
            }],
            closed: true,
        })
    }

    #[test]
    fn native_svg_reopens_with_the_declared_page_clip_and_group() {
        let tmp = tempfile::tempdir().unwrap();
        let resources = Resources::new(tmp.path()).unwrap();
        let color = Color::Appearance(Appearance::Rgb([21, 84, 68]));
        let ring = vec![circle(10 * MM), circle(2 * MM)];
        let fill = Layer::Fill {
            region: ring.clone(),
            color: color.clone(),
            overprint: false,
        };
        let stroke = Layer::Stroke {
            path: Arc::new(Path {
                start: (0, 0),
                segments: vec![
                    Segment::Line((MM, 0)),
                    Segment::Cubic((MM, MM), (2 * MM, MM), (2 * MM, 0)),
                ],
                closed: false,
            }),
            color,
            width: 200_000,
            overprint: false,
        };
        let group = Layer::Group {
            layers: vec![Arc::new(fill), Arc::new(stroke)],
            opacity: 0.5,
        };
        let clip = Arc::new(Layer::Clip(ring, Arc::new(group)));
        let placed = Layer::Transform((1., 0., 0., 1., 15 * MM, 12 * MM), clip);
        let output = export(&[Arc::new(placed)], &resources, PAGE).unwrap();
        let xml = std::str::from_utf8(&output).unwrap();
        assert!(xml.contains(r#"width="44mm" height="32mm""#));
        assert!(xml.contains("matrix(1 0 0 -1 2 31)"));
        assert!(xml.contains("matrix(1 0 0 1 15 12)"));
        assert!(xml.contains(r##"fill="#155444" fill-rule="evenodd""##));
        assert!(xml.contains(r#"clip-rule="evenodd""#));
        assert!(
            xml.contains(r#"stroke-width="0.2" stroke-linecap="butt" stroke-linejoin="round""#)
        );
        assert_eq!(xml.matches("opacity=").count(), 1);
        assert!(xml.contains("M10 0A10 10 0 0 1 -10 0A10 10 0 0 1 10 0Z"));
        let tree = usvg::Tree::from_data(&output, &Default::default()).unwrap();
        assert_eq!(tree.clip_paths().len(), 1);
        assert!(tree.root().has_children());
    }

    #[test]
    fn arc_flags_follow_pf_sweep_including_major_arcs() {
        for (ccw, flag, sign) in [
            (true, "0 1", 1),
            (false, "1 0", 1),
            (true, "1 1", -1),
            (false, "0 0", -1),
        ] {
            let mut out = String::new();
            arc(&mut out, (MM, 0), (0, 0), (0, sign * MM), ccw).unwrap();
            assert_eq!(out, format!("A1 1 0 {flag} 0 {sign}"));
        }
        assert!(arc(&mut String::new(), (1, 0), (0, 0), (2, 0), true).is_err());
    }

    #[test]
    fn repeated_vector_placements_share_one_anonymous_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("private.svg");
        fs::write(&source, include_bytes!("../tests/fixtures/carton/pine.svg")).unwrap();
        let mut resources = Resources::new(tmp.path()).unwrap();
        let graphic = Arc::new(Graphic {
            file: "private.svg".into(),
            size: Some((25 * MM, 25 * MM)),
            art: Art::Svg,
        });
        resources.resolve(&graphic).unwrap();
        fs::write(source, b"changed").unwrap();
        let layer = Arc::new(Layer::Resource(graphic));
        let second = Arc::new(Layer::Transform(
            (1., 0., 0., 1., 10 * MM, 0),
            layer.clone(),
        ));
        let out = export(&[layer, second], &resources, PAGE).unwrap();
        let xml = std::str::from_utf8(&out).unwrap();
        assert!(!xml.contains("private"));
        assert_eq!(xml.matches("id=\"asset0\"").count(), 1);
        assert!(xml.contains("xlink:href=\"#asset0\""));
        let tree = usvg::Tree::from_data(&out, &Default::default()).unwrap();
        let width = tree.root().abs_bounding_box().width() * 25.4 / 96.;
        assert!((width - 34.5).abs() < 0.001, "{width}");
    }

    #[test]
    fn svg_embeds_only_explicit_srgb_samples_and_strips_private_metadata() {
        let tmp = tempfile::tempdir().unwrap();
        for trusted in [false, true] {
            let mut bytes = Vec::new();
            {
                let mut enc = png::Encoder::new(&mut bytes, 2, 1);
                enc.set_color(png::ColorType::Rgba);
                if trusted {
                    enc.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
                }
                enc.add_text_chunk("Comment".into(), "private".into())
                    .unwrap();
                enc.write_header()
                    .unwrap()
                    .write_image_data(&[0, 10, 20, 30, 40, 50, 60, 70])
                    .unwrap();
            }
            fs::write(tmp.path().join("private.png"), bytes).unwrap();
            let mut resources = Resources::new(tmp.path()).unwrap();
            let graphic = Arc::new(Graphic {
                file: "private.png".into(),
                size: Some((10 * MM, 9 * MM)),
                art: Art::Raster,
            });
            resources.resolve(&graphic).unwrap();
            let out = export(&[Arc::new(Layer::Resource(graphic))], &resources, PAGE);
            if !trusted {
                assert!(out.unwrap_err().contains("sRGB"));
                continue;
            }
            let xml = String::from_utf8(out.unwrap()).unwrap();
            assert!(xml.contains("matrix(1 0 0 -1 0 9)"));
            let data = xml
                .split("data:image/png;base64,")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap();
            let bytes = STANDARD.decode(data).unwrap();
            assert!(!bytes.windows(7).any(|w| w == b"private"));
            let png = crate::graphics::raster::parse(&bytes, Some((10 * MM, 9 * MM))).unwrap();
            assert!(png.srgb);
            assert_eq!(png.rgba8(), [0, 10, 20, 30, 40, 50, 60, 70]);
        }
    }

    #[test]
    fn refuses_lossy_color_substitution_and_overprint() {
        let tmp = tempfile::tempdir().unwrap();
        let resources = Resources::new(tmp.path()).unwrap();
        let ink = Ink {
            name: "Pine Green".into(),
            alternate: Some(Appearance::Rgb([21, 84, 68])),
        };
        for (color, overprint) in [
            (Color::Appearance(Appearance::Lab([40., 0., 0.])), false),
            (Color::Appearance(Appearance::Rgb([0; 3])), true),
            (Color::Tints(vec![(ink, 1.)]), false),
            (Color::Tints(vec![]), false),
        ] {
            let layer = Arc::new(Layer::Fill {
                region: vec![circle(MM)],
                color,
                overprint,
            });
            assert!(export(&[layer], &resources, PAGE).is_err());
        }
        assert!(export(&[], &resources, [0., 0., 0., 1.]).is_err());
    }
}
