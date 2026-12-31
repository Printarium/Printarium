//! Synthetic test profiles only. No press characterization is implied.
use moxcms::{
    ColorProfile, DataColorSpace, LutDataType, LutStore, LutType, LutWarehouse, Matrix3d,
    ProfileClass, Xyzd,
};

pub(crate) fn narrow_rgb() -> ColorProfile {
    let mut p = ColorProfile::new_srgb();
    p.cicp = None;
    let (r, g, b) = (p.red_colorant, p.green_colorant, p.blue_colorant);
    // Move primaries towards the neutral axis while leaving white unchanged.
    let shrink = |a: Xyzd| Xyzd {
        x: 0.7 * a.x + 0.1 * (r.x + g.x + b.x),
        y: 0.7 * a.y + 0.1 * (r.y + g.y + b.y),
        z: 0.7 * a.z + 0.1 * (r.z + g.z + b.z),
    };
    p.red_colorant = shrink(r);
    p.green_colorant = shrink(g);
    p.blue_colorant = shrink(b);
    p
}

// A synthetic device that prints only K. Each LUT has two samples per axis.
// Lab L drives K in B2A1, and A2B1 returns L from K with neutral a,b.
pub(crate) fn black_only_cmyk() -> ColorProfile {
    let mut p = ColorProfile::default();
    let srgb = ColorProfile::new_srgb();
    p.white_point = srgb.white_point;
    p.media_white_point = Some(srgb.white_point);
    p.profile_class = ProfileClass::OutputDevice;
    p.color_space = DataColorSpace::Cmyk;
    p.pcs = DataColorSpace::Lab;
    let ramp = |channels: u8| LutStore::Store16([0, 65535].repeat(usize::from(channels)));
    let table = |input, output, values| {
        Some(LutWarehouse::Lut(LutDataType {
            num_input_channels: input,
            num_output_channels: output,
            num_clut_grid_points: 2,
            matrix: Matrix3d::IDENTITY,
            num_input_table_entries: 2,
            num_output_table_entries: 2,
            input_table: ramp(input),
            output_table: ramp(output),
            clut_table: LutStore::Store16(values),
            lut_type: LutType::Lut16,
        }))
    };
    p.lut_a_to_b_colorimetric = table(
        4,
        3,
        (0..16)
            .flat_map(|i| [if i % 2 == 0 { 65535 } else { 0 }, 32896, 32896])
            .collect(),
    );
    p.lut_b_to_a_colorimetric = table(
        3,
        4,
        (0..8)
            .flat_map(|i| [0, 0, 0, if i < 4 { 65535 } else { 0 }])
            .collect(),
    );
    p
}

// Author a v4.2 test profile with the same synthetic response for all intents.
pub(crate) fn exchange_profile() -> Vec<u8> {
    let mut icc = black_only_cmyk();
    icc.description = Some(moxcms::ProfileText::Localizable(vec![
        moxcms::LocalizableString::new("en".into(), "US".into(), "Synthetic CMYK".into()),
    ]));
    icc.copyright = moxcms::ColorProfile::new_srgb().copyright;
    icc.lut_a_to_b_perceptual = icc.lut_a_to_b_colorimetric.clone();
    icc.lut_a_to_b_saturation = icc.lut_a_to_b_colorimetric.clone();
    icc.lut_b_to_a_perceptual = icc.lut_b_to_a_colorimetric.clone();
    icc.lut_b_to_a_saturation = icc.lut_b_to_a_colorimetric.clone();
    let mut bytes = icc.encode().unwrap();
    bytes[8..12].copy_from_slice(&[4, 0x20, 0, 0]);
    bytes
}
