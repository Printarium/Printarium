//! Bind one local record at the original drawing positions. The quiet zone
//! contributes no marks, so existing artwork remains subject to normal checks.
use crate::{
    graphics::{IDENTITY, Transform, compose, matrix, mm},
    ir::{Art, Color, Layer, Part, Path, Point, Segment, Variable},
};
use qrcode::{EcLevel, QrCode, Version, bits::Bits};
use serde::de::{Deserializer, Error, MapAccess, Visitor};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

struct Fields;
impl<'de> Visitor<'de> for Fields {
    type Value = Values;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a record with unique string fields")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut fields = BTreeMap::new();
        while let Some((name, value)) = map.next_entry::<String, String>()? {
            if fields.insert(name, value).is_some() {
                return Err(M::Error::custom("duplicate field"));
            }
        }
        Ok(fields)
    }
}

pub(crate) const MAX_RECORD_BYTES: usize = 64 * 1024;
type Values = BTreeMap<String, String>;

/// One private input per command. Delay reporting parse failures until the
/// first binding so they retain the entry's source location.
pub struct Record(Result<Values, String>);

impl Record {
    pub fn new(data: impl AsRef<[u8]>) -> Self {
        Self(parse(data.as_ref()))
    }

    pub(crate) fn fields(&self) -> Result<&Values, String> {
        self.0.as_ref().map_err(Clone::clone)
    }
}

fn parse(data: &[u8]) -> Result<Values, String> {
    if data.len() > MAX_RECORD_BYTES {
        return Err("variable record exceeds 64 KiB".into());
    }
    let mut input = serde_json::Deserializer::from_slice(data);
    input
        .deserialize_map(Fields)
        .and_then(|fields| input.end().map(|_| fields))
        .map_err(|_| "expected one JSON record with unique string fields and string values".into())
}

/// Stage all substitutions before replacing any side of the design.
pub(crate) fn bind(design: &mut [Arc<Part>], data: Option<&Record>) -> Result<(), String> {
    let fields = data.map(Record::fields).transpose()?;
    let mut job = Binding {
        fields,
        variables: vec![],
        edges: HashSet::new(),
        in_bleed: false,
        remaining: 250_000,
    };
    let mut changes = Vec::new();
    for (i, part) in design.iter().enumerate() {
        for (side, artwork) in part.printed_sides() {
            job.edges.clear();
            let layers = job.layers(&artwork.layers, 0, IDENTITY)?;
            if !job.variables.is_empty() {
                changes.push((i, side, layers, std::mem::take(&mut job.variables)));
            }
        }
    }
    for (i, side, layers, variables) in changes {
        let part = Arc::make_mut(&mut design[i]);
        part.plan_mut(side).variables = variables;
        let Some(layers) = layers else { continue };
        part.artwork_mut(side).layers = layers;
    }
    Ok(())
}

struct Binding<'a> {
    fields: Option<&'a Values>,
    variables: Vec<Variable>,
    edges: HashSet<String>,
    in_bleed: bool,
    remaining: usize,
}

impl Binding<'_> {
    // Charge every occurrence, even when PF reused a shared drawing tree.
    fn charge(&mut self, amount: usize) -> Result<(), String> {
        self.remaining = self
            .remaining
            .checked_sub(amount)
            .ok_or("variable binding exceeds the layer and QR module budget")?;
        Ok(())
    }

    fn layers(
        &mut self,
        src: &[Arc<Layer>],
        depth: usize,
        at: Transform,
    ) -> Result<Option<Vec<Arc<Layer>>>, String> {
        let mut out = None;
        for (i, layer) in src.iter().enumerate() {
            if let Some(bound) = self.layer(layer, depth, at)? {
                out.get_or_insert_with(|| src.to_vec())[i] = bound;
            }
        }
        Ok(out)
    }

    fn layer(
        &mut self,
        node: &Layer,
        depth: usize,
        at: Transform,
    ) -> Result<Option<Arc<Layer>>, String> {
        if depth > 96 {
            return Err("variable binding exceeds the layer depth limit".into());
        }
        self.charge(1)?;
        Ok(match node {
            Layer::Group { layers, opacity } => self.layers(layers, depth + 1, at)?.map(|layers| {
                Arc::new(Layer::Group {
                    layers,
                    opacity: *opacity,
                })
            }),
            Layer::Bleed { layer, edges, id } => {
                if self.in_bleed {
                    return Err("nested bleed permissions are not allowed".into());
                }
                if let Some(id) = id
                    && !self.edges.insert(id.clone())
                {
                    return Err(format!("duplicate bleed edge id {id} on the same side"));
                }
                self.in_bleed = true;
                let child = self.layer(layer, depth + 1, at)?;
                self.in_bleed = false;
                let Some(layer) = child else { return Ok(None) };
                self.charge(edges.as_ref().map_or(0, Vec::len))?;
                Some(Arc::new(Layer::Bleed {
                    layer,
                    edges: edges.clone(),
                    id: id.clone(),
                }))
            }
            Layer::Clip(area, child) => {
                let Some(child) = self.layer(child, depth + 1, at)? else {
                    return Ok(None);
                };
                self.charge(area.len())?;
                Some(Arc::new(Layer::Clip(area.clone(), child)))
            }
            Layer::Transform(m, child) => self
                .layer(child, depth + 1, compose(at, matrix(*m))?)?
                .map(|child| Arc::new(Layer::Transform(*m, child))),
            Layer::Resource(g) => {
                let Art::Variable { id, field, .. } = &g.art else {
                    return Ok(None);
                };
                self.variables.push(Variable {
                    id: id.clone(),
                    field: field.clone(),
                    matrix_mm: at,
                    size_mm: mm(g.size.unwrap_or_default()),
                    modules: None,
                });
                let Some(fields) = &self.fields else {
                    return Ok(None);
                };
                let value = fields
                    .get(field)
                    .ok_or_else(|| format!("variable code {id} needs record field {field}"))?;
                let code = encode(value).ok_or_else(|| {
                    format!("variable code {id} needs a nonempty value that fits a QR symbol")
                })?;
                self.charge(code.width().pow(2))?;
                self.variables.last_mut().unwrap().modules = Some(code.width());
                let fill = modules(code, g.size.unwrap_or_default()).ok_or_else(|| {
                    format!(
                        "variable code {id} frame is too small for the QR symbol and quiet zone"
                    )
                })?;
                Some(Arc::new(fill))
            }
            Layer::Fill { .. } | Layer::Stroke { .. } => None,
        })
    }
}

fn encode(value: &str) -> Option<QrCode> {
    if value.trim().is_empty() || value.len() > 8192 {
        return None;
    }
    if value.is_ascii() {
        return QrCode::new(value).ok();
    }
    // Explicit UTF-8 ECI prevents automatic interpretation as Shift JIS.
    (1..=40).find_map(|n| {
        let mut bits = Bits::new(Version::Normal(n));
        bits.push_eci_designator(26).ok()?;
        bits.push_byte_data(value.as_bytes()).ok()?;
        bits.push_terminator(EcLevel::M).ok()?;
        QrCode::with_bits(bits, EcLevel::M).ok()
    })
}

fn modules(code: QrCode, (w, h): Point) -> Option<Layer> {
    let n = code.width() as i64;
    let pitch = w.min(h) / (n + 8);
    if pitch <= 0 {
        return None;
    }
    let x0 = (w - n * pitch) / 2;
    let y0 = (h - n * pitch) / 2;
    let mut region = Vec::new();
    // Each contiguous dark run is a closed rectangle. QR rows start at the top.
    for row in 0..n {
        let y = y0 + (n - 1 - row) * pitch;
        let mut start = None;
        for col in 0..=n {
            let x = x0 + col * pitch;
            if col < n && code[(col as usize, row as usize)] == qrcode::Color::Dark {
                start.get_or_insert(x);
            } else if let Some(left) = start.take() {
                region.push(Arc::new(Path {
                    start: (left, y),
                    segments: vec![
                        Segment::Line((x, y)),
                        Segment::Line((x, y + pitch)),
                        Segment::Line((left, y + pitch)),
                    ],
                    closed: true,
                }));
            }
        }
    }
    Some(Layer::Fill {
        region,
        color: Color::black(),
        overprint: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::Graphic;

    fn variable(field: &str) -> Arc<Layer> {
        Arc::new(Layer::Resource(Arc::new(Graphic {
            file: Default::default(),
            size: Some((3300, 2900)),
            art: Art::Variable {
                id: field.into(),
                field: field.into(),
            },
        })))
    }

    #[test]
    fn dark_runs_match_the_symbol_in_reading_coordinates() {
        let qr = QrCode::new("LOT-7").unwrap();
        assert_eq!(qr.width(), 21);
        let Layer::Fill {
            region,
            color: Color::Tints(tints),
            overprint: false,
        } = modules(qr.clone(), (3300, 2900)).unwrap()
        else {
            panic!()
        };
        assert_eq!(tints.len(), 1);
        assert_eq!((tints[0].0.name.as_str(), tints[0].1), ("Black", 1.0));
        let mut actual = [[false; 33]; 29];
        for rect in region {
            let (x, y) = rect.start;
            let (right, top) = rect.segments[1].end();
            assert_eq!(top - y, 100);
            actual[y as usize / 100][x as usize / 100..right as usize / 100].fill(true);
        }
        for (y, row) in actual.iter().enumerate() {
            for (x, dark) in row.iter().enumerate() {
                let inside = (6..27).contains(&x) && (4..25).contains(&y);
                assert_eq!(*dark, inside && qr[(x - 6, 24 - y)] == qrcode::Color::Dark);
            }
        }
        assert!(modules(qr, (28, 1000)).is_none());
    }

    #[test]
    fn both_sides_bind_atomically_without_disclosing_record_values() {
        let mut part = Part::default();
        part.front.layers.push(variable("lot"));
        let transform = (0., 1., -1., 0., 10, 20);
        part.reverse
            .layers
            .push(Arc::new(Layer::Transform(transform, variable("url"))));
        let original = Arc::new(part);
        let mut design = [original.clone()];
        for data in [
            r#"{"lot":"secret"}"#,
            r#"{"lot":"secret","url":""}"#,
            r#"{"lot":"secret","url":10}"#,
            r#"{"lot":"secret","lot":"B","url":"A"}"#,
            r#"{"lot":"secret","url":"A"} {}"#,
        ] {
            let error = bind(&mut design, Some(&Record::new(data.as_bytes()))).unwrap_err();
            assert!(!error.contains("secret"));
            assert!(Arc::ptr_eq(&original, &design[0]));
        }
        bind(
            &mut design,
            Some(&Record::new(r#"{"lot":"批次七","url":"A"}"#.as_bytes())),
        )
        .unwrap();
        assert!(matches!(&*design[0].front.layers[0], Layer::Fill { .. }));
        let Layer::Transform(m, child) = &*design[0].reverse.layers[0] else {
            panic!()
        };
        assert_eq!(*m, transform);
        assert!(matches!(**child, Layer::Fill { .. }));
        assert!(matches!(&*original.front.layers[0], Layer::Resource(_)));
    }
}
