//! Helpers for the job template tests: a config with templates, and what `cigen validate`
//! reports for it.

use super::fixture_repo::FixtureRepo;

/// A `cigen.yml` with `templates` and one job `test` with `job`'s lines.
pub fn config(templates: &str, job: &str) -> String {
    format!(
        "provider: github\ntemplates:\n{templates}workflows:\n  ci:\n    jobs:\n      test:\n{job}        \
         image: rust:latest\n        steps:\n          - run: make\n"
    )
}

/// The `(code, message)` of each error `cigen validate` reports.
pub fn errors(config: &str) -> Vec<(String, String)> {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config);
    let output = super::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| {
            (
                error["code"].as_str().unwrap().to_string(),
                error["message"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

/// Each error's `(message, suggestion)` from `cigen validate` in `repo`, with `args`.
pub fn validate_json(repo: &FixtureRepo, args: &[&str]) -> Vec<(String, String)> {
    let output = super::cigen()
        .current_dir(repo.path())
        .arg("validate")
        .args(args)
        .args(["--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| {
            (
                error["message"].as_str().unwrap_or_default().to_string(),
                error["suggestion"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

/// [`validate_json`] for a `cigen.yml`.
pub fn errors_with_help(config: &str) -> Vec<(String, String)> {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config);
    validate_json(&repo, &[])
}

pub fn refused(config: &str, expected: &str) {
    let found = errors(config);
    assert!(
        found
            .iter()
            .any(|(code, message)| code == "invalid_template" && message.contains(expected)),
        "expected an invalid_template error containing {expected:?}: {found:?}"
    );
}
