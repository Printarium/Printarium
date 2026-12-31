//! PF declarations are immutable. Resolve local references only once, at emit.
mod coverage;
pub(super) mod placement;
mod rules;
use super::{
    Env, Value,
    builtin::{charge_blank, items, length_or_zero, name},
    charge, shapes,
};
use crate::preflight::Status;
use crate::{ast::Span, diagnostic::Diagnostic, ir::*, loader::Program, topology::Edge};
pub(super) use coverage::Mask;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
type Result<T> = std::result::Result<T, String>;
pub(super) type Site = (usize, Span);

#[derive(Debug, Clone)]
pub(super) struct Draft {
    pub(super) blank: Arc<Blank>,
    pub(super) id: Option<String>,
    pose: Pose,
    layers: [Vec<Arc<Layer>>; 2],
    steps: Vec<Arc<Step>>,
    placements: Vec<Placement>,
    checks: Vec<Arc<Requirement>>,
    site: Site,
}

impl Draft {
    pub(super) fn new(blank: Arc<Blank>, site: Site) -> Self {
        Self {
            blank,
            id: None,
            pose: Pose::default(),
            layers: Default::default(),
            steps: vec![],
            placements: vec![],
            checks: vec![],
            site,
        }
    }

    pub(super) fn page(
        size: Point,
        layer: Arc<Layer>,
        bytes: &mut usize,
        span: Span,
    ) -> Result<Arc<Self>> {
        let face = shapes::rect((0, 0), size)?;
        shapes::reserve(bytes, &face)?;
        charge(bytes, size_of::<Self>() + size_of::<Blank>())?;
        let blank = crate::form::fold(vec![face], vec![], 0, 0)?;
        let mut draft = Self::new(Arc::new(blank), (0, span));
        draft.layers[Side::Front.index()].push(layer);
        Ok(Arc::new(draft))
    }

    fn reserve(&self, bytes: &mut usize) -> Result<()> {
        charge(
            bytes,
            size_of::<Self>()
                + (self.layers[0].len()
                    + self.layers[1].len()
                    + self.steps.len()
                    + self.checks.len())
                    * size_of::<Arc<Layer>>(),
        )?;
        Ok(())
    }

    pub(super) fn named(mut self: Arc<Self>, name: String, bytes: &mut usize) -> Result<Arc<Self>> {
        if Arc::strong_count(&self) > 1 {
            self.reserve(bytes)?;
        }
        Arc::make_mut(&mut self).id = Some(name);
        Ok(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    id: Option<String>,
    recipe: String,
    side: Side,
    role: Role,
}
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Role {
    Trace,
    Cover(Option<String>, bool),
    Place(String),
}

#[derive(Debug, Clone)]
pub(super) struct Step {
    key: Key,
    action: Arc<Action>,
    after: Vec<Key>,
    site: Site,
}
#[derive(Debug)]
enum Action {
    Trace(Region),
    Cover {
        needs_blend: bool,
        layers: Vec<Arc<Layer>>,
        ink: Option<Ink>,
        under: bool,
    },
    Place {
        frame: Edge,
        envelope: Edge,
        field: String,
        angle: i64,
    },
}

impl Step {
    fn reference(&self) -> Result<Key> {
        if self.key.id.is_none() {
            return Err("a referenced step requires an id".into());
        }
        Ok(self.key.clone())
    }
}

#[derive(Debug)]
pub(super) struct Requirement {
    site: Site,
    kind: Condition,
    pub(super) owner: Option<Arc<Blank>>,
}
#[derive(Debug)]
enum Condition {
    Assembly(Check),
    Contact(usize, String, usize, i64),
    Surface {
        area: Region,
        before: Option<Key>,
        side: Side,
        test: Test,
    },
}
#[derive(Debug)]
enum Test {
    NoInk(Vec<Ink>),
    NoVarnish,
    Solid(Ink),
}

fn extend_layers(layers: &mut [Vec<Arc<Layer>>; 2], args: &Env) -> Result<()> {
    for side in Side::ALL {
        if let Some(value) = args.get(side.name()) {
            layers[side.index()].extend(value.layers()?);
        }
    }
    Ok(())
}

pub(super) fn part(f: &str, a: &Env, bytes: &mut usize, site: Site) -> Result<Value> {
    let mut p = if f == "part" {
        Draft::new(a["blank"].blank()?, site)
    } else {
        let base = a["part"].part()?;
        base.reserve(bytes)?;
        (*base).clone()
    };
    if f == "instance" {
        if p.id.is_some() {
            return Err("only an anonymous part may be instanced".into());
        }
        p.id = Some(name(&a["key"])?);
        if let Some(pose) = a.get("pose") {
            p.pose = pose.pose()?
        }
    }
    p.site = site;
    extend_layers(&mut p.layers, a)?;
    for v in items(a.get("marks"))? {
        p.steps.push(v.step()?)
    }
    placement::apply(&mut p, items(a.get("placed"))?, bytes)?;
    for v in items(a.get("checks"))? {
        let check = v.check()?;
        if check
            .owner
            .as_ref()
            .is_some_and(|b| !Arc::ptr_eq(b, &p.blank))
        {
            return Err("check refers to a face from a different blank".into());
        }
        if let Condition::Assembly(Check::Bond { region, .. }) = &check.kind {
            charge(bytes, size_of_val(region.as_slice()))?;
        }
        p.checks.push(check);
    }
    Ok(Value::Part(Arc::new(p)))
}

pub(super) fn requirement(f: &str, a: &Env, site: Site) -> Result<Value> {
    let kind = match f {
        "gap" => Condition::Assembly(Check::Gap {
            inner: a["inner"].index()?,
            outer: a["outer"].index()?,
            clearance: a["clearance"].length()?,
        }),
        "bond" => Condition::Assembly(Check::Bond {
            inner: a["inner"].index()?,
            outer: a["outer"].index()?,
            region: a["area"].region()?,
            separation: length_or_zero(a.get("separation"))?,
        }),
        "contact" => Condition::Contact(
            a["local"].index()?,
            name(&a["other"])?,
            a["face"].index()?,
            length_or_zero(a.get("separation"))?,
        ),
        _ => {
            let before = a.get("before").map(|v| v.step()?.reference()).transpose()?;
            let side = a
                .get("side")
                .map(Value::side)
                .transpose()?
                .unwrap_or_else(|| before.as_ref().map_or(Side::Front, |k| k.side));
            if before.as_ref().is_some_and(|k| k.side != side) {
                return Err("check and target step have different sides".into());
            }
            let test = match f {
                "solid_ink" => Test::Solid((*a["ink"].ink()?).clone()),
                "no_ink" => Test::NoInk(
                    items(a.get("except"))?
                        .iter()
                        .map(|x| Ok((*x.ink()?).clone()))
                        .collect::<Result<_>>()?,
                ),
                _ => Test::NoVarnish,
            };
            Condition::Surface {
                area: a["area"].region()?,
                before,
                side,
                test,
            }
        }
    };
    Ok(Value::Check(Arc::new(Requirement {
        site,
        kind,
        owner: None,
    })))
}

pub(super) fn operation(f: &str, a: &Env, site: Site, bytes: &mut usize) -> Result<Value> {
    match f {
        "qr" => return Ok(Value::CodeFormat),
        "solid" | "level" | "union" | "intersect" | "subtract" => {
            return coverage::make(f, a, bytes);
        }
        "after" => {
            let later = a["later"].step()?;
            later.reference()?;
            let mut step = (*later).clone();
            let prev = a["earlier"].step()?.reference()?;
            if !step.after.contains(&prev) {
                step.after.push(prev)
            }
            charge(bytes, step.after.len() * size_of::<Key>())?;
            step.site = site;
            return Ok(Value::Step(Arc::new(step)));
        }
        _ => (),
    }
    let id = a.get("id").map(name).transpose()?;
    let side = a.get("side").map_or(Ok(Side::Front), Value::side)?;
    let recipe = match f {
        "trace" | "cover" => name(&a["recipe"])?,
        "later" | "variable" => "qr".into(),
        _ => f.to_owned(),
    };
    let action = match f {
        "trace" => {
            if recipe == "cut" {
                return Err("cut is reserved for full cuts derived from the blank".into());
            }
            Action::Trace(a["paths"].paths()?)
        }
        "later" | "variable" => {
            let frame = shapes::rectangle(&a["area"].region()?)?;
            let field = name(&a["field"])?;
            let angle = a.get("angle").map_or(Ok(0), Value::angle)?;
            let ((x, y), (u, v)) = frame;
            let w = u.checked_sub(x).ok_or("code width overflow")?;
            let h = v.checked_sub(y).ok_or("code height overflow")?;
            let (s, c) = match angle.rem_euclid(360_000_000) {
                0 => (0., 1.),
                90_000_000 => (1., 0.),
                180_000_000 => (0., -1.),
                270_000_000 => (-1., 0.),
                a => crate::form::radians(a).sin_cos(),
            };
            if f == "variable" {
                let tx = x as f64 + ((1. - c) * w as f64 + s * h as f64) / 2.;
                let ty = y as f64 + ((1. - c) * h as f64 - s * w as f64) / 2.;
                let g = Graphic {
                    file: Default::default(),
                    size: Some((w, h)),
                    art: Art::Variable {
                        id: id.unwrap(),
                        field,
                    },
                };
                return Ok(Value::Layer(Arc::new(Layer::Transform(
                    (c, s, -s, c, tx.round() as i64, ty.round() as i64),
                    Arc::new(Layer::Resource(Arc::new(g))),
                ))));
            }
            let dx = ((c.abs() - 1.) * w as f64 + s.abs() * h as f64) / 2.;
            let dy = ((c.abs() - 1.) * h as f64 + s.abs() * w as f64) / 2.;
            let (dx, dy) = (dx.ceil() as i64, dy.ceil() as i64);
            let envelope = (
                (x.saturating_sub(dx), y.saturating_sub(dy)),
                (u.saturating_add(dx), v.saturating_add(dy)),
            );
            Action::Place {
                frame,
                envelope,
                field,
                angle,
            }
        }
        _ => {
            let (ink, under) = if f == "ink" {
                (Some((*a["ink"].ink()?).clone()), a["under"].flag()?)
            } else {
                (None, false)
            };
            let mask = if f == "varnish" {
                Arc::new(Mask::solid(a["area"].region()?, 1.))
            } else {
                a["mask"].mask()?
            };
            Action::Cover {
                needs_blend: mask.needs_blend(),
                layers: mask.layers(bytes)?,
                ink,
                under,
            }
        }
    };
    let role = match &action {
        Action::Trace(_) => Role::Trace,
        Action::Cover { ink, under, .. } => {
            Role::Cover(ink.as_ref().map(|i| i.name.clone()), *under)
        }
        Action::Place { field, .. } => Role::Place(field.clone()),
    };
    Ok(Value::Step(Arc::new(Step {
        key: Key {
            id,
            recipe,
            side,
            role,
        },
        action: Arc::new(action),
        after: vec![],
        site,
    })))
}

pub(super) fn assemble(
    drafts: &[Arc<Draft>],
    material_count: usize,
    program: &Program,
    span: Span,
    bytes: &mut usize,
    record: Option<&crate::variable::Record>,
) -> super::Result<Design> {
    let err = |(id, span): Site, e: &str| program.error(id, span, e);
    let mut names = HashMap::new();
    for (i, d) in drafts.iter().enumerate() {
        if let Some(key) = &d.id
            && let Some(first) = names.insert(key, i)
        {
            return Err(err(
                d.site,
                &format!("duplicate part {key} at emit indices {first} and {i}"),
            ));
        }
    }
    let mut design = vec![];
    for (i, d) in drafts.iter().enumerate() {
        let b = &d.blank;
        charge_blank(bytes, b)?;
        charge(
            bytes,
            (d.layers[0].len() + d.layers[1].len()) * size_of::<Arc<Layer>>()
                + d.checks.len() * size_of::<Check>()
                + d.steps.len() * 256,
        )?;
        let mut part = Part {
            faces: b.faces.clone(),
            material: b.material.clone(),
            joints: b.joints.clone(),
            pose: d.pose.clone(),
            placements: d.placements.clone(),
            id: d.id.clone(),
            ..Default::default()
        };
        for side in Side::ALL {
            part.artwork_mut(side).layers = d.layers[side.index()].clone();
        }
        for check in &d.checks {
            part.checks.push(match &check.kind {
                Condition::Assembly(c) => {
                    if let Check::Bond { region, .. } = c {
                        charge(bytes, size_of_val(region.as_slice()))?
                    }
                    c.clone()
                }
                Condition::Contact(face, key, other, separation) => {
                    let j = *names
                        .get(key)
                        .ok_or_else(|| err(check.site, &format!("unknown part {key}")))?;
                    if i == j {
                        return Err(err(check.site, "contact requires a different part"));
                    }
                    if j >= material_count {
                        return Err(err(check.site, "contact requires a physical part"));
                    }
                    Check::Contact {
                        face: *face,
                        other: (j, *other),
                        separation: *separation,
                    }
                }
                Condition::Surface { .. } => continue,
            });
        }
        design.push(Arc::new(part));
    }
    crate::variable::bind(&mut design, record).map_err(|e| err((0, span), &e))?;
    for (d, p) in drafts.iter().zip(&mut design) {
        let part = Arc::make_mut(p);
        rules::bind(d, part, program, bytes)?;
    }
    Ok(design)
}
