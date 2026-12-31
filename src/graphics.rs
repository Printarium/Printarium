//! Job-local graphic snapshots. Coordinates crossing this boundary are millimetres.
pub mod pdf;
pub mod raster;
mod resources;
pub mod svg;
pub use pdf::PageBoxes;
pub use resources::{Content, Inspection, Resolved, Resources};

use crate::ir::{Matrix, Point};
use lopdf::{Document, Object, Stream, dictionary};

// moxcms defaults to the current second. Keep the generated profile identical
// across jobs, including when comparing a spot alternate on later re-import.
// Never rewrite an embedded source profile or a supplied destination profile.
fn srgb_profile(gray: bool) -> Result<Vec<u8>, String> {
    standard_profile(gray, false)
}

pub(crate) fn standard_profile(gray: bool, exchange: bool) -> Result<Vec<u8>, String> {
    let mut profile = moxcms::ColorProfile::new_srgb();
    if gray {
        let mut mono = moxcms::ColorProfile::new_gray_with_gamma(1.);
        mono.gray_trc = profile.red_trc;
        profile = mono;
    }
    // ISO 15930-7 uses ICC through 4.2. Author our matrix/TRC profiles
    // without CICP. Never change the version of a supplied profile.
    if exchange {
        profile.cicp = None;
    }
    // moxcms 0.8 writes "now" even when creation_date_time is set. Normalize
    // only our generated, ID-less ICC header to 2000-01-01 00:00:00 UTC.
    let mut bytes = profile.encode().map_err(|e| e.to_string())?;
    if bytes.get(84..100) != Some(&[0; 16]) {
        return Err("cannot set a fixed ICC timestamp because the built-in profile header or ID has changed".into());
    }
    bytes[24..36].copy_from_slice(&[7, 208, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
    if exchange {
        bytes[8..12].copy_from_slice(&[4, 0x20, 0, 0]);
    }
    Ok(bytes)
}

pub fn srgb(dst: &mut Document) -> Result<Object, String> {
    let bytes = srgb_profile(false)?;
    let profile = dst.add_object(Stream::new(
        dictionary! { "N"=>3, "Alternate"=>"DeviceRGB" },
        bytes,
    ));
    Ok(Object::Array(vec!["ICCBased".into(), profile.into()]))
}

pub type Transform = [f64; 6];
pub const IDENTITY: Transform = [1., 0., 0., 1., 0., 0.];
pub fn reflection((lo, hi): (Point, Point)) -> Transform {
    [
        -1.,
        0.,
        0.,
        1.,
        (i128::from(lo.0) + i128::from(hi.0)) as f64 / 1e6,
        0.,
    ]
}
pub fn mm((x, y): Point) -> (f64, f64) {
    (x as f64 / 1e6, y as f64 / 1e6)
}
pub fn matrix((a, b, c, d, x, y): Matrix) -> Transform {
    let (x, y) = mm((x, y));
    [a, b, c, d, x, y]
}
pub fn compose(
    [a, b, c, d, x, y]: Transform,
    [e, f, g, h, u, v]: Transform,
) -> Result<Transform, String> {
    let m = [
        a * e + c * f,
        b * e + d * f,
        a * g + c * h,
        b * g + d * h,
        a * u + c * v + x,
        b * u + d * v + y,
    ];
    if m.iter().any(|v| !v.is_finite()) || m[0] * m[3] == m[1] * m[2] {
        return Err("layer transform overflows or is singular".into());
    }
    Ok(m)
}
pub fn point([a, b, c, d, x, y]: Transform, (u, v): (f64, f64)) -> (f64, f64) {
    (a * u + c * v + x, b * u + d * v + y)
}

/// Minimum sampling density over all directions, including shear and rotation.
pub fn density(
    size: Point,
    pixels: (u32, u32),
    [a, b, c, d, _, _]: Transform,
) -> Result<f64, String> {
    let (w, h) = mm(size);
    let (sx, sy) = (w / f64::from(pixels.0), h / f64::from(pixels.1));
    let (a, b, c, d) = (a * sx, b * sx, c * sy, d * sy);
    let sigma = (libm::hypot(a + d, b - c) + libm::hypot(a - d, b + c)) * 0.5;
    let ppi = 25.4 / sigma;
    if ppi.is_finite() && ppi > 0. {
        Ok(ppi)
    } else {
        Err("cannot determine the effective image PPI".into())
    }
}
