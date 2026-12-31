//! Relative-colorimetric gamut preview. Inputs and display output are
//! unassociated sRGB triples. This does not predict paper white or spot inks.
use moxcms::{
    ColorProfile, DataColorSpace, Layout, LutWarehouse, ProfileClass, RenderingIntent,
    ToneReprCurve, Transform16BitExecutor, TransformOptions,
};
use std::sync::Arc;

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
mod tests;

/// Per ICC profile, including profiles extracted from an image or PDF.
pub(crate) const MAX_PROFILE: usize = 8 * 1024 * 1024;
const BLOCK: usize = 4096;

pub struct Profile {
    pub(crate) description: Option<String>,
    device: Layout,
    to_device: Arc<Transform16BitExecutor>,
    to_display: Arc<Transform16BitExecutor>,
}

impl std::fmt::Debug for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Profile")
            .field("space", &self.space())
            .finish_non_exhaustive()
    }
}

fn error(e: moxcms::CmsError) -> String {
    format!("ICC parsing or color conversion failed: {e}")
}

/// Header and tag count must be present. Each consumer checks its supported versions.
pub(crate) fn has_header(bytes: &[u8]) -> bool {
    (132..=MAX_PROFILE).contains(&bytes.len())
        && bytes[..4] == (bytes.len() as u32).to_be_bytes()
        && &bytes[36..40] == b"acsp"
}

// moxcms tolerates unknown or missing tags when reading profiles as metadata.
// Check the complete directory before allowing any rendering transform.
fn directory(bytes: &[u8]) -> Result<bool, String> {
    if !has_header(bytes) || !matches!(bytes[8], 2 | 4) {
        return Err("invalid ICC header, version or length".into());
    }
    let field = |p: usize| u32::from_be_bytes(bytes[p..p + 4].try_into().unwrap()) as usize;
    if field(64) > 3 {
        return Err("invalid rendering intent in ICC header".into());
    }
    let count = field(128);
    if !(1..=1024).contains(&count) || 132 + 12 * count > bytes.len() {
        return Err("invalid or oversized ICC tag table".into());
    }
    let mut names = std::collections::HashSet::new();
    let mut spans = Vec::with_capacity(count);
    let mut has_tables = false;
    for i in 0..count {
        let at = 132 + 12 * i;
        let key = &bytes[at..at + 4];
        let (start, length) = (field(at + 4), field(at + 8));
        if !names.insert(key)
            || start < 132 + count * 12
            || length < 8
            || length > bytes.len().saturating_sub(start)
        {
            return Err("duplicate or out-of-bounds ICC tag".into());
        }
        if matches!(&key[..3], b"D2B" | b"B2D") {
            return Err("unsupported ICC multi-process element transform".into());
        }
        spans.push((start, start + length));
        has_tables |= matches!(&key[..3], b"A2B" | b"B2A");
    }
    // Equal data may be shared by multiple tags. Partial overlaps are ambiguous.
    spans.sort_unstable();
    spans.dedup();
    if spans.windows(2).any(|pair| pair[0].1 > pair[1].0) {
        return Err("ICC tag data overlaps partially".into());
    }
    Ok(has_tables)
}

fn shaper(target: &ColorProfile) -> Result<(), String> {
    if !target.is_matrix_shaper()
        || target.pcs != DataColorSpace::Xyz
        || target
            .rgb_to_xyz_matrix()
            .determinant()
            .is_none_or(|v| v.abs() < 1e-10)
    {
        return Err(
            "ICC profile requires an invertible RGB primary matrix and three tone curves".into(),
        );
    }
    for trc in [&target.red_trc, &target.green_trc, &target.blue_trc]
        .into_iter()
        .flatten()
    {
        if let ToneReprCurve::Lut(values) = trc
            && !values.is_sorted()
        {
            return Err("non-monotonic ICC tone curve".into());
        }
        let eval = trc.make_linear_evaluator().map_err(error)?;
        let mut previous = eval.evaluate_value(0.);
        let first = previous;
        for n in 1..=256 {
            let value = eval.evaluate_value(n as f32 / 256.);
            if !value.is_finite() || value < previous {
                return Err("invalid or non-monotonic ICC tone curve".into());
            }
            previous = value;
        }
        if !first.is_finite() || previous <= first {
            return Err("degenerate ICC tone curve".into());
        }
    }
    Ok(())
}

fn table(lut: Option<&LutWarehouse>, input: u8, output: u8) -> Result<(), String> {
    let Some(lut) = lut else {
        return Err(
            "ICC profile requires both A2B1 and B2A1 tables for relative colorimetric rendering"
                .into(),
        );
    };
    let valid = match lut {
        LutWarehouse::Lut(t) => {
            t.num_input_channels == input
                && t.num_output_channels == output
                && t.num_clut_grid_points >= 2
        }
        LutWarehouse::Multidimensional(t) => {
            t.num_input_channels == input
                && t.num_output_channels == output
                && t.clut.is_some()
                && t.grid_points[..usize::from(input)].iter().all(|n| *n >= 2)
        }
    };
    if !valid {
        return Err(format!(
            "ICC lookup table requires {input} inputs, {output} outputs and a valid color grid"
        ));
    }
    Ok(())
}

pub fn parse(bytes: &[u8]) -> Result<Profile, String> {
    let has_tables = directory(bytes)?;
    let target = ColorProfile::new_from_slice(bytes).map_err(error)?;
    let device = match (target.color_space, target.profile_class) {
        (DataColorSpace::Rgb, ProfileClass::DisplayDevice | ProfileClass::OutputDevice) => {
            Layout::Rgb
        }
        // In moxcms the fourth sample is K when the profile declares CMYK.
        (DataColorSpace::Cmyk, ProfileClass::OutputDevice) => Layout::Rgba,
        _ => return Err("expected an RGB display, RGB output or CMYK output profile".into()),
    };
    if has_tables || device == Layout::Rgba {
        if !matches!(target.pcs, DataColorSpace::Xyz | DataColorSpace::Lab) {
            return Err("ICC profile connection space must be XYZ or Lab".into());
        }
        let channels = device.channels() as u8;
        table(target.lut_a_to_b_colorimetric.as_ref(), channels, 3)?;
        table(target.lut_b_to_a_colorimetric.as_ref(), 3, channels)?;
    } else {
        shaper(&target)?;
    }
    let srgb = ColorProfile::new_srgb();
    let options = TransformOptions {
        rendering_intent: RenderingIntent::RelativeColorimetric,
        allow_use_cicp_transfer: false,
        prefer_fixed_point: false,
        ..TransformOptions::default()
    };
    let to_device = srgb
        .create_transform_16bit(Layout::Rgb, &target, device, options)
        .map_err(error)?;
    let to_display = target
        .create_transform_16bit(device, &srgb, Layout::Rgb, options)
        .map_err(error)?;
    use moxcms::ProfileText::*;
    let description = match target.description {
        Some(PlainString(text)) => Some(text),
        Some(Localizable(items)) => items.into_iter().next().map(|s| s.value),
        Some(Description(text)) => Some(if text.unicode_string.is_empty() {
            text.ascii_string
        } else {
            text.unicode_string
        }),
        None => None,
    }
    .map(|s| s.trim_matches(char::is_control).trim().to_owned());
    Ok(Profile {
        description,
        device,
        to_device,
        to_display,
    })
}

impl Profile {
    pub fn space(&self) -> &'static str {
        if self.device == Layout::Rgb {
            "RGB"
        } else {
            "CMYK"
        }
    }

    /// Preserve intermediate device precision without allocating a second full image.
    pub fn simulate(&self, rgb: &[u8]) -> Result<Vec<u8>, String> {
        if !rgb.len().is_multiple_of(3) {
            return Err("ICC soft proofing requires RGB8 pixels without alpha".into());
        }
        let count = BLOCK.min(rgb.len() / 3);
        let mut display = vec![0u16; count * 3];
        let mut device = vec![0u16; count * self.device.channels()];
        let mut result = Vec::with_capacity(rgb.len());
        for chunk in rgb.chunks(BLOCK * 3) {
            let display = &mut display[..chunk.len()];
            let device = &mut device[..chunk.len() / 3 * self.device.channels()];
            for (d, &s) in display.iter_mut().zip(chunk) {
                *d = u16::from(s) * 257;
            }
            self.to_device.transform(display, device).map_err(error)?;
            self.to_display.transform(device, display).map_err(error)?;
            result.extend(display.iter().map(|v| ((u32::from(*v) + 128) / 257) as u8));
        }
        Ok(result)
    }
}
