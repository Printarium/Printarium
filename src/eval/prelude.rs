//! Operations that need stable identity, geometry or instancing in the host.
use super::{
    Env, Value,
    builtin::{form, name},
    production::{self, placement::Tile},
};
use crate::ir::{Blank, Joint, Link, Placement, Region};
use std::{collections::BTreeMap, sync::Arc};

type Result<T> = std::result::Result<T, String>;

#[derive(Debug)]
pub(super) enum Host {
    Panel(String, Region),
    Seam(String, String, i64, String),
    Face(Arc<Blank>, usize),
    Tile(Arc<Tile>),
    Placement(Placement, Arc<Tile>),
}

impl Value {
    pub(super) fn host(&self) -> Result<&Host> {
        let Self::Host(v) = self else {
            return Err("expected a host value".into());
        };
        Ok(v)
    }
    fn face(&self) -> Result<(&Arc<Blank>, usize)> {
        let Host::Face(b, i) = self.host()? else {
            return Err("expected a face".into());
        };
        Ok((b, *i))
    }
}

fn develop(a: &Env, bytes: &mut usize) -> Result<Value> {
    let mut names = BTreeMap::new();
    let mut faces = Vec::new();
    for panel in a["panels"].list()? {
        let Host::Panel(key, r) = panel.host()? else {
            return Err("expected a panel".into());
        };
        super::charge(
            bytes,
            size_of::<Region>() + key.len() + size_of_val(r.as_slice()),
        )?;
        if names.insert(key.clone(), faces.len()).is_some() {
            return Err(format!("duplicate panel {key}"));
        }
        faces.push(r.clone());
    }
    let index = |k: &str| {
        names
            .get(k)
            .copied()
            .ok_or_else(|| format!("unknown panel {k}"))
    };
    let mut links = Vec::new();
    for seam in a["seams"].list()? {
        let Host::Seam(i, j, angle, mark) = seam.host()? else {
            return Err("expected a seam".into());
        };
        super::charge(bytes, size_of::<Link>() + mark.len())?;
        links.push(Link {
            joint: Joint {
                a: index(i)?,
                b: index(j)?,
                angle: *angle,
                mark: mark.clone(),
            },
            width: None,
        });
    }
    let corners = a.get("corners").map(Value::text).transpose()?;
    let mut blank = crate::form::develop(
        faces,
        links,
        a["thickness"].length()?,
        a["radius"].length()?,
        corners.as_deref().unwrap_or("relief"),
    )?;
    blank.names = names;
    Ok(Value::Blank(Arc::new(blank)))
}

fn lookup(blank: &Blank, key: &Value) -> Result<usize> {
    let key = name(key)?;
    Ok(*blank
        .names
        .get(&key)
        .ok_or_else(|| format!("unknown panel {key}"))?)
}

pub(super) fn call(
    f: &str,
    site: production::Site,
    mut a: Env,
    bytes: &mut usize,
) -> Result<Value> {
    use Host::*;
    let h = match f {
        "panel" => {
            let region = crate::shapes::rect(
                (a["x"].length()?, a["y"].length()?),
                (a["w"].length()?, a["h"].length()?),
            )?;
            super::shapes::reserve(bytes, &region)?;
            Panel(name(&a["key"])?, region)
        }
        "hinge" => {
            let mark = a
                .get("mark")
                .map(Value::text)
                .transpose()?
                .unwrap_or_default();
            if matches!(&*mark, "cut" | "slit") {
                return Err("cut and slit cannot label a joint".into());
            }
            Seam(
                name(&a["a"])?,
                name(&a["b"])?,
                a["angle"].angle()?,
                mark.to_string(),
            )
        }
        "develop" => return develop(&a, bytes),
        "face" => {
            let blank = a["blank"].blank()?;
            let id = lookup(&blank, &a["key"])?;
            Face(blank, id)
        }
        "locate" | "on" => {
            let (b, i) = a["face"].face()?;
            a.insert("blank".into(), Value::Blank(b.clone()));
            a.insert("face".into(), Value::Int(i.into()));
            return form(if f == "locate" { "point" } else { "place" }, &a, bytes);
        }
        "clearance" | "bond" | "contact" => {
            let owner = if f == "contact" {
                let (b, i) = a["local"].face()?;
                let other = a["other"].part()?;
                let j = lookup(&other.blank, &a["face"])?;
                let key = other
                    .id
                    .as_ref()
                    .ok_or("contact requires a named instance")?;
                let owner = b.clone();
                a.insert("local".into(), Value::Int(i.into()));
                a.insert("other".into(), Value::Text(key.as_str().into()));
                a.insert("face".into(), Value::Int(j.into()));
                owner
            } else {
                let (b, i) = a["inner"].face()?;
                let (c, j) = a["outer"].face()?;
                if !Arc::ptr_eq(b, c) {
                    return Err("faces belong to different blanks".into());
                }
                let owner = b.clone();
                a.insert("inner".into(), Value::Int(i.into()));
                a.insert("outer".into(), Value::Int(j.into()));
                owner
            };
            let mut v =
                production::requirement(if f == "clearance" { "gap" } else { f }, &a, site)?;
            if let Value::Check(r) = &mut v {
                Arc::get_mut(r).unwrap().owner = Some(owner)
            }
            return Ok(v);
        }
        "tile" => Tile(Arc::new(production::placement::tile(&a, bytes)?)),
        "place" => {
            let Tile(t) = a["tile"].host()? else {
                return Err("expected a tile".into());
            };
            Placement(
                crate::ir::Placement {
                    key: name(&a["key"])?,
                    origin: a["at"].point()?,
                    size: t.size,
                },
                t.clone(),
            )
        }
        _ => return Err("unknown host operation".into()),
    };
    super::charge(bytes, size_of::<Host>())?;
    Ok(Value::Host(Arc::new(h)))
}
