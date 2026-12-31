//! PF value conversion and allocation accounting for geometric constructors.
use super::{Env, Value, builtin::length_or_zero, charge};
pub(crate) use crate::shapes::*;
use crate::{
    form,
    ir::{Joint, Link, Path, Region},
};
use std::sync::Arc;
type Result<T> = std::result::Result<T, String>;

pub(super) fn reserve(bytes: &mut usize, region: &Region) -> Result<()> {
    for p in region {
        charge(
            bytes,
            size_of::<Path>() + size_of_val(p.segments.as_slice()),
        )?;
    }
    Ok(())
}

pub(super) fn shape(f: &str, a: &Env, bytes: &mut usize) -> Result<Value> {
    let region = match f {
        "flat" | "bifold" => {
            let two = f == "bifold";
            let size = a[if two { "panel" } else { "size" }].point()?;
            let mut faces = vec![rect((0, 0), size)?];
            let mut links = vec![];
            if two {
                faces.push(rect((size.0, 0), size)?);
                links.push(Link {
                    joint: Joint {
                        a: 0,
                        b: 1,
                        angle: 90_000_000,
                        mark: "crease".into(),
                    },
                    width: None,
                });
            }
            for face in &faces {
                reserve(bytes, face)?;
            }
            let blank = form::fold(faces, links, length_or_zero(a.get("thickness"))?, 0)?;
            return Ok(Value::Blank(Arc::new(blank)));
        }
        "rect" => rect(a["at"].point()?, a["size"].point()?)?,
        "disk" => disk(a["at"].point()?, a["r"].length()?)?,
        "outset" => {
            let area = a["area"].region()?;
            let amount = a["amount"].length()?;
            if amount == 0 {
                return Ok(a["area"].clone());
            }
            outset(&area, amount)?
        }
        "opposite" => {
            let area = a["area"].region()?;
            reserve(bytes, &area)?;
            let flipped = reflect(&area, &a["blank"].blank()?.faces)?;
            return Ok(Value::List(flipped.into_iter().map(Value::Path).collect()));
        }
        _ => return Err("unknown paper shape".into()),
    };
    reserve(bytes, &region)?;
    Ok(Value::List(region.into_iter().map(Value::Path).collect()))
}
