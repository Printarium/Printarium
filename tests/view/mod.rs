use super::cli_result;
use serde_json::Value;
use std::{ffi::OsStr, path::Path};

/// Fixture keys use the shared PM. Absolute PF files stand alone.
pub fn run(entry: &Path, out: &Path, view: &str, ok: bool) -> Value {
    let mut args: Vec<&OsStr> = vec!["build".as_ref()];
    let root = if entry.is_relative() {
        args.push("--entry".as_ref());
        Path::new("tests/fixtures")
    } else {
        entry.parent().unwrap()
    };
    args.extend([
        entry.as_os_str(),
        "--view".as_ref(),
        view.as_ref(),
        "--out".as_ref(),
        out.as_os_str(),
    ]);
    let mut result = cli_result::run(root, args, ok);
    if ok {
        assert_eq!(result["published"], true);
        assert_eq!(result["phase"], "view");
        result["views"][0]["data"].take()
    } else {
        result["diagnostics"].take()
    }
}
