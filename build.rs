fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let epoch = std::env::var("SOURCE_DATE_EPOCH").unwrap_or_else(|_| {
        std::time::UNIX_EPOCH
            .elapsed()
            .unwrap()
            .as_secs()
            .to_string()
    });
    println!("cargo:rustc-env=PRINTARIUM_EPOCH={epoch}");
    #[cfg(feature = "typeset")]
    extract_fonts();
}

// Only the three approved faces enter the runtime image. Fail on upstream byte changes.
#[cfg(feature = "typeset")]
fn extract_fonts() {
    use sha2::{Digest, Sha256};
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    for (i, name, expected) in [
        (
            0,
            "LibertinusSerif-Regular.otf",
            "FCF06307A77367394FCB0CCB241E59EEA70DBA3D732BE309647611224679C733",
        ),
        (
            1,
            "LibertinusSerif-Bold.otf",
            "0264914210ED51B3231EBC92CE529E9F2E166BA9EEBF0CD4A579558690A27B64",
        ),
        (
            8,
            "NewCMMath-Regular.otf",
            "D66AC1CC91C55C24D3636AE2DF1238076DEBDFF51841F9893FC5419CC2DF3DF7",
        ),
    ] {
        let bytes = typst_assets::fonts().nth(i).expect("missing font");
        assert_eq!(format!("{:X}", Sha256::digest(bytes)), expected, "{name}");
        std::fs::write(out.join(name), bytes).expect("write embedded font");
    }
}
