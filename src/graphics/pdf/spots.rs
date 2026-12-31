//! PF alternates can only describe a single linear tint response. Keep the
//! source space and function even when that equivalence cannot be proven.
use super::{Dictionary, Document, Ink, Object, error, numbers, resolve};
use crate::ir::Appearance;
use sha2::{Digest, Sha256};

fn srgb(doc: &Document, profile: &Object) -> bool {
    let Ok((_, Object::Stream(stream))) = doc.dereference(profile) else {
        return false;
    };
    if stream
        .dict
        .get_deref(b"N", doc)
        .and_then(Object::as_i64)
        .ok()
        != Some(3)
        || stream
            .dict
            .get(b"Range")
            .is_ok_and(|range| numbers(doc, range).ok() != Some([0., 1., 0., 1., 0., 1.]))
    {
        return false;
    }
    let Ok(bytes) = stream.get_plain_content_with_limit(64 * 1024) else {
        return false;
    };
    // Krilla 0.8.2's sRGB-v2-magic.icc and sRGB-v4.icc, pinned by Cargo.lock.
    // Neither the PDF /N entry nor an ICC description alone identifies sRGB.
    matches!(
        format!("{:x}", Sha256::digest(&bytes)).as_str(),
        "af4efe28f6d311799865f325ba39184a2e978b113ca74124d60af7de22b105f4"
            | "c56e1685d888f5edb92fe07f2750f387f8fe8e91b32ff8fb0b56bfbbb9458353"
    ) || [false, true].into_iter().any(|exchange| {
        crate::graphics::standard_profile(false, exchange).is_ok_and(|rgb| bytes == rgb)
    })
}

pub(crate) fn linear(doc: &Document, space: &Object, function: &Object) -> Option<Appearance> {
    let f = resolve(doc, function).ok()?.as_dict().ok()?;
    if f.get_deref(b"FunctionType", doc).ok()?.as_i64().ok()? != 2
        || f.get_deref(b"N", doc).ok()?.as_float_f64().ok()? != 1.
        || numbers(doc, f.get(b"Domain").ok()?).ok()? != [0., 1.]
    {
        return None;
    }
    let start: [f64; 3] = numbers(doc, f.get(b"C0").ok()?).ok()?;
    let end: [f64; 3] = numbers(doc, f.get(b"C1").ok()?).ok()?;
    if f.has(b"Range") {
        let bounds: [f64; 6] = numbers(doc, f.get(b"Range").ok()?).ok()?;
        for i in 0..3 {
            let interval = bounds[2 * i]..=bounds[2 * i + 1];
            if !interval.contains(&start[i]) || !interval.contains(&end[i]) {
                return None;
            }
        }
    }
    let [kind, params] = resolve(doc, space).ok()?.as_array().ok()?.as_slice() else {
        return None;
    };
    match resolve(doc, kind).ok()?.as_name().ok()? {
        b"ICCBased" if start == [1.; 3] && srgb(doc, params) => {
            let rgb = end.map(|v| (255. * v).round() as u8);
            if end
                .iter()
                .zip(rgb)
                .any(|(&v, n)| !(0.0..=1.0).contains(&v) || (v - f64::from(n) / 255.).abs() > 1e-6)
            {
                return None;
            }
            Some(Appearance::Rgb(rgb))
        }
        b"Lab" if start == [100., 0., 0.] => {
            let dict = resolve(doc, params).ok()?.as_dict().ok()?;
            if d50(doc, dict, end)? {
                Some(Appearance::Lab(end))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn d50(doc: &Document, d: &Dictionary, [l, a, b]: [f64; 3]) -> Option<bool> {
    let [x, y, z] = numbers(doc, d.get(b"WhitePoint").ok()?).ok()?;
    if (x - 0.9642).abs() > 0.0001
        || y != 1.
        || (z - 0.8249).abs() > 0.0004
        || d.has(b"BlackPoint") && numbers(doc, d.get(b"BlackPoint").ok()?).ok()? != [0.; 3]
    {
        return None;
    }
    let [amin, amax, bmin, bmax] = if let Ok(range) = d.get(b"Range") {
        numbers(doc, range).ok()?
    } else {
        [-100., 100., -100., 100.]
    };
    Some(
        (0.0..=100.0).contains(&l)
            && amin <= 0.
            && amax >= 0.
            && bmin <= 0.
            && bmax >= 0.
            && (amin..=amax).contains(&a)
            && (bmin..=bmax).contains(&b),
    )
}

pub(super) fn inspect(doc: &Document, items: &[Object], inks: &mut Vec<Ink>) -> Result<(), String> {
    let Some(first) = items.first() else {
        return Ok(());
    };
    let (names, alternate) = match resolve(doc, first)?.as_name() {
        Ok(b"Separation") if items.len() == 4 => (&items[1..2], linear(doc, &items[2], &items[3])),
        Ok(b"DeviceN") if (4..=5).contains(&items.len()) => (
            resolve(doc, &items[1])?
                .as_array()
                .map_err(error)?
                .as_slice(),
            None,
        ),
        Ok(b"Separation" | b"DeviceN") => {
            return Err("incomplete PDF spot color space definition".into());
        }
        _ => return Ok(()),
    };
    if names.is_empty() || names.len() > 32 {
        return Err("invalid PDF colorant count".into());
    }
    let mut seen = std::collections::HashSet::new();
    for entry in names {
        let bytes = resolve(doc, entry)?.as_name().map_err(error)?;
        let name = std::str::from_utf8(bytes).map_err(|_| "PDF colorant name must be UTF-8")?;
        if name.is_empty()
            || name.trim() != name
            || name.chars().any(char::is_control)
            || matches!(name, "All" | "None")
            || !seen.insert(name)
        {
            return Err(format!("invalid or duplicate PDF colorant name {name:?}"));
        }
        inks.push(Ink {
            name: name.into(),
            alternate: alternate.clone(),
        });
    }
    Ok(())
}
