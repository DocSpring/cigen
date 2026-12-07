//! `cigen validate --format json` on a one-file config, for tests of config errors.

use serde_json::Value;

use tempfile::tempdir;

/// `cigen validate --format json` on a `cigen.yml`: whether it passed, and each error's
/// `(code, path, message and suggestion)`.
pub fn validate(config: &str) -> (bool, Vec<(String, String, String)>) {
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("cigen.yml"), config).unwrap();
    let output = super::cigen()
        .current_dir(dir.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let errors = report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| {
            let path: Vec<&str> = error["path"]
                .as_array()
                .unwrap()
                .iter()
                .map(|part| part.as_str().unwrap())
                .collect();
            (
                error["code"].as_str().unwrap().to_string(),
                path.join("."),
                // The message, then its fix.
                format!(
                    "{} {}",
                    error["message"].as_str().unwrap(),
                    error["suggestion"].as_str().unwrap_or_default()
                ),
            )
        })
        .collect();
    (output.status.success(), errors)
}
