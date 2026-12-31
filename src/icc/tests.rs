use super::*;
use fixtures::{black_only_cmyk, narrow_rgb};

#[test]
fn profile_header_requires_the_exact_size_and_includes_the_limit() {
    for n in [131, 132, MAX_PROFILE, MAX_PROFILE + 1] {
        let mut bytes = vec![0; n];
        bytes[36..40].copy_from_slice(b"acsp");
        assert!(!has_header(&bytes));
        bytes[..4].copy_from_slice(&(n as u32).to_be_bytes());
        assert_eq!(has_header(&bytes), matches!(n, 132 | MAX_PROFILE));
    }
}

#[test]
fn srgb_round_trip_preserves_pixels_even_across_blocks() {
    let bytes = ColorProfile::new_srgb().encode().unwrap();
    let profile = parse(&bytes).unwrap();
    assert_eq!(profile.space(), "RGB");
    let pixels = (0..BLOCK * 3 + 9).map(|n| n as u8).collect::<Vec<_>>();
    let output = profile.simulate(&pixels).unwrap();
    assert_eq!(output.len(), pixels.len());
    assert!(output.iter().zip(&pixels).all(|(u, v)| u.abs_diff(*v) <= 1));
    assert!(profile.simulate(&[1, 2, 3, 4]).is_err());
    assert!(profile.simulate(&[]).unwrap().is_empty());
}

#[test]
fn narrower_primaries_clip_saturated_colors_but_preserve_neutrals() {
    let profile = parse(&narrow_rgb().encode().unwrap()).unwrap();
    let sample = [255, 0, 0, 128, 128, 128, 255, 255, 255, 0, 0, 0];
    let result = profile.simulate(&sample).unwrap();
    assert!(
        result[0] < 250 && result[1] > 30 && result[2] > 30,
        "{result:?}"
    );
    assert!(
        result[3..]
            .iter()
            .zip(&sample[3..])
            .all(|(u, v)| u.abs_diff(*v) <= 1),
        "{result:?}"
    );
}

#[test]
fn invalid_headers_channels_and_noninvertible_profiles_are_rejected() {
    let bytes = ColorProfile::new_srgb().encode().unwrap();
    for (start, patch) in [
        (36, b"junk"),
        (12, b"link"),
        (16, b"GRAY"),
        (16, b"CMYK"),
        (20, b"Lab "),
        (64, &4u32.to_be_bytes()),
        (128, &u32::MAX.to_be_bytes()),
    ] {
        let mut bad = bytes.clone();
        bad[start..start + 4].copy_from_slice(patch);
        assert!(parse(&bad).is_err(), "{start}");
    }
    assert!(parse(&bytes[..bytes.len() - 1]).is_err());
    assert!(parse(&[]).is_err());
    let mut p = narrow_rgb();
    p.blue_colorant = p.red_colorant;
    assert!(parse(&p.encode().unwrap()).is_err());
    let mut p = narrow_rgb();
    p.red_trc = Some(ToneReprCurve::Lut(vec![0, 50000, 10000, 65535]));
    assert!(parse(&p.encode().unwrap()).is_err());
    let gray = ColorProfile::new_gray_with_gamma(2.2);
    assert!(parse(&gray.encode().unwrap()).is_err());
    let mut wrong_channels = black_only_cmyk().encode().unwrap();
    wrong_channels[16..20].copy_from_slice(b"RGB ");
    assert!(parse(&wrong_channels).is_err());
}

#[test]
fn bidirectional_cmyk_uses_black_as_ink_and_rejects_a_missing_direction() {
    let mut target = black_only_cmyk();
    let profile = parse(&target.encode().unwrap()).unwrap();
    assert_eq!(profile.space(), "CMYK");
    let output = profile
        .simulate(&[0, 0, 0, 255, 255, 255, 255, 0, 0])
        .unwrap();
    assert!(output[..3].iter().all(|&v| v < 5), "{output:?}");
    assert!(output[3..6].iter().all(|&v| v > 250), "{output:?}");
    assert!(
        (100..170).contains(&output[6])
            && output[6].abs_diff(output[7]) < 5
            && output[6].abs_diff(output[8]) < 5,
        "{output:?}"
    );
    target.lut_b_to_a_colorimetric = None;
    assert!(parse(&target.encode().unwrap()).is_err());
    target.lut_a_to_b_colorimetric = None;
    assert!(parse(&target.encode().unwrap()).is_err());
}
