//! Expand a placed tile once. Reverse artwork is authored in reading coordinates.
use super::super::prelude::Host;
use super::*;

#[derive(Debug)]
pub(in crate::eval) struct Tile {
    pub(in crate::eval) size: Point,
    art: [Vec<Arc<Layer>>; 2],
    marks: Vec<Arc<Step>>,
}

pub(in crate::eval) fn tile(a: &Env, bytes: &mut usize) -> Result<Tile> {
    let size = a["size"].point()?;
    if size.0 <= 0 || size.1 <= 0 {
        return Err("tile dimensions must be positive".into());
    }
    let mut art = [vec![], vec![]];
    extend_layers(&mut art, a)?;
    let marks = items(a.get("marks"))?;
    charge(
        bytes,
        (art[0].len() + art[1].len() + marks.len()) * size_of::<Arc<Layer>>(),
    )?;
    Ok(Tile {
        size,
        art,
        marks: marks.iter().map(Value::step).collect::<Result<_>>()?,
    })
}

fn point(p: Point, d: Point) -> Result<Point> {
    Ok((
        p.0.checked_add(d.0).ok_or("placed x overflow")?,
        p.1.checked_add(d.1).ok_or("placed y overflow")?,
    ))
}
fn moved(r: &Region, d: Point, bytes: &mut usize) -> Result<Region> {
    shapes::reserve(bytes, r)?;
    let shift = |p: &mut Point| -> Result<()> {
        *p = point(*p, d)?;
        Ok(())
    };
    r.iter()
        .map(|p| {
            let mut path = (**p).clone();
            shift(&mut path.start)?;
            for seg in &mut path.segments {
                match seg {
                    Segment::Line(a) => shift(a)?,
                    Segment::Cubic(a, b, c) => {
                        shift(a)?;
                        shift(b)?;
                        shift(c)?
                    }
                    Segment::Arc { center, to, .. } => {
                        shift(center)?;
                        shift(to)?
                    }
                }
            }
            Ok(Arc::new(path))
        })
        .collect()
}

fn mask(l: &Layer, d: Point, bytes: &mut usize) -> Result<Arc<Layer>> {
    charge(bytes, size_of::<Layer>())?;
    Ok(Arc::new(match l {
        Layer::Fill {
            region,
            color,
            overprint,
        } => Layer::Fill {
            region: moved(region, d, bytes)?,
            color: color.clone(),
            overprint: *overprint,
        },
        Layer::Clip(region, layer) => Layer::Clip(moved(region, d, bytes)?, mask(layer, d, bytes)?),
        Layer::Group { layers, opacity } => Layer::Group {
            layers: layers
                .iter()
                .map(|l| mask(l, d, bytes))
                .collect::<Result<_>>()?,
            opacity: *opacity,
        },
        _ => return Err("unexpected layer in coverage".into()),
    }))
}

fn qualify(prefix: &str, v: &str) -> String {
    format!("{prefix}/{v}")
}

fn scoped(l: &Arc<Layer>, prefix: &str, bytes: &mut usize, depth: usize) -> Result<Arc<Layer>> {
    if depth > 128 {
        return Err("tile layer nesting is too deep".into());
    }
    charge(bytes, size_of::<Layer>())?;
    let next = |l: &Arc<Layer>, b: &mut usize| scoped(l, prefix, b, depth + 1);
    Ok(Arc::new(match &**l {
        Layer::Resource(g) => {
            let Art::Variable { id, field } = &g.art else {
                return Ok(l.clone());
            };
            charge(bytes, id.len() + field.len() + 2 * prefix.len())?;
            Layer::Resource(Arc::new(Graphic {
                file: g.file.clone(),
                size: g.size,
                art: Art::Variable {
                    id: qualify(prefix, id),
                    field: qualify(prefix, field),
                },
            }))
        }
        Layer::Clip(r, c) => {
            charge(bytes, size_of_val(r.as_slice()))?;
            Layer::Clip(r.clone(), next(c, bytes)?)
        }
        Layer::Transform(m, c) => Layer::Transform(*m, next(c, bytes)?),
        Layer::Group { layers, opacity } => Layer::Group {
            layers: layers
                .iter()
                .map(|l| next(l, bytes))
                .collect::<Result<_>>()?,
            opacity: *opacity,
        },
        Layer::Bleed { layer, edges, id } => {
            if let Some(r) = edges {
                charge(bytes, size_of_val(r.as_slice()))?
            }
            Layer::Bleed {
                layer: next(layer, bytes)?,
                edges: edges.clone(),
                id: id.as_ref().map(|v| qualify(prefix, v)),
            }
        }
        _ => return Ok(l.clone()),
    }))
}

fn mark(s: &Step, prefix: &str, d: Point, bytes: &mut usize) -> Result<Arc<Step>> {
    let key = |k: &Key, bytes: &mut usize| -> Result<Key> {
        charge(
            bytes,
            size_of::<Key>() + k.recipe.len() + prefix.len() + k.id.as_ref().map_or(0, String::len),
        )?;
        let mut k = k.clone();
        k.id = k.id.map(|id| qualify(prefix, &id));
        if let Role::Place(field) = &mut k.role {
            *field = qualify(prefix, field)
        }
        Ok(k)
    };
    let edge = |&(a, b): &Edge| -> Result<Edge> { Ok((point(a, d)?, point(b, d)?)) };
    let action = match &*s.action {
        Action::Trace(r) => Action::Trace(moved(r, d, bytes)?),
        Action::Cover {
            needs_blend,
            layers,
            ink,
            under,
        } => Action::Cover {
            needs_blend: *needs_blend,
            layers: layers
                .iter()
                .map(|l| mask(l, d, bytes))
                .collect::<Result<_>>()?,
            ink: ink.clone(),
            under: *under,
        },
        Action::Place {
            frame,
            envelope,
            field,
            angle,
        } => Action::Place {
            frame: edge(frame)?,
            envelope: edge(envelope)?,
            field: qualify(prefix, field),
            angle: *angle,
        },
    };
    Ok(Arc::new(Step {
        key: key(&s.key, bytes)?,
        action: Arc::new(action),
        after: s
            .after
            .iter()
            .map(|k| key(k, bytes))
            .collect::<Result<_>>()?,
        site: s.site,
    }))
}

pub(super) fn apply(p: &mut Draft, places: &[Value], bytes: &mut usize) -> Result<()> {
    if places.is_empty() {
        return Ok(());
    }
    let ((x0, y0), (x1, y1)) = shapes::extents(p.blank.faces.iter().flatten())?;
    let mut keys = HashSet::new();
    for v in places {
        let Value::Host(h) = v else {
            return Err("expected a placement".into());
        };
        let Host::Placement(pos, t) = &**h else {
            return Err("expected a placement".into());
        };
        let key = &pos.key;
        if !keys.insert(key) {
            return Err(format!("duplicate placement {key}"));
        }
        let (x, y) = pos.origin;
        let (u, v) = point(pos.origin, t.size)?;
        if x < x0 || y < y0 || u > x1 || v > y1 {
            return Err(format!("placement {key} outside blank bounds"));
        }
        let back =
            i64::try_from(x0 as i128 + x1 as i128 - u as i128).map_err(|_| "reverse x overflow")?;
        let origins = [pos.origin, (back, y)];
        charge(bytes, size_of::<Placement>() + key.len())?;
        p.placements.push(pos.clone());
        for (i, &(x, y)) in origins.iter().enumerate() {
            for l in &t.art[i] {
                p.layers[i].push(Arc::new(Layer::Transform(
                    (1., 0., 0., 1., x, y),
                    scoped(l, key, bytes, 0)?,
                )))
            }
        }
        let mut ordinal = HashMap::new();
        let used: HashSet<_> = t.marks.iter().filter_map(|s| s.key.id.as_deref()).collect();
        let mut generated = HashSet::new();
        for s in &t.marks {
            let mut step = mark(s, key, origins[s.key.side.index()], bytes)?;
            if s.key.id.is_none() {
                let kind = &s.key.recipe;
                let count = ordinal.entry(kind).or_insert(0usize);
                let id = loop {
                    *count += 1;
                    let id = if *count == 1 {
                        kind.clone()
                    } else {
                        format!("{kind}/{count}")
                    };
                    charge(bytes, id.len())?;
                    if !used.contains(id.as_str()) && generated.insert(id.clone()) {
                        break id;
                    }
                };
                Arc::get_mut(&mut step).unwrap().key.id = Some(qualify(key, &id));
            }
            p.steps.push(step)
        }
    }
    Ok(())
}
