//! CLI tests use the current binary and consume only this invocation's protocol response.
use serde_json::Value;
use std::{ffi::OsStr, path::Path, process::Command};

pub fn run(dir: &Path, args: impl IntoIterator<Item = impl AsRef<OsStr>>, ok: bool) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_prtm"));
    let out = cmd
        .current_dir(dir)
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    let response = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(i32::from(!ok)),
        "{cmd:?}\n{response}\n{stderr}"
    );
    assert!(stderr.is_empty(), "{cmd:?}\n{stderr}");
    let object: Value =
        serde_json::from_str(&response).unwrap_or_else(|e| panic!("{e}\n{response}"));
    assert_eq!(object["ok"], ok, "{object}");
    assert_eq!(object["schema"], "printarium.result/3");
    if !ok {
        assert_eq!(object["published"], false);
        assert!(!object["diagnostics"].as_array().unwrap().is_empty());
    }
    object
}
