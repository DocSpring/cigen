//! `planner: { runs_on: … }`, the runner of the planner and the gate, at the top level or on a
//! workflow. A runner whose planner can't be trusted to hash as the jobs do (Windows, one an
//! expression picks) and a setting nothing uses are config errors that say what to write.

use crate::support;

use serde_json::Value;
use tempfile::tempdir;

/// `cigen validate --format json` on a `cigen.yml`: whether it passed, and each error's
/// `(code, path, message and suggestion)`.
fn validate(config: &str) -> (bool, Vec<(String, String, String)>) {
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("cigen.yml"), config).unwrap();
    let output = support::cigen()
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

/// A config with `top` (top-level keys), a workflow `ci` with `skip` and `workflow` (its keys).
fn config(top: &str, skip: &str, workflow: &str) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n    skip: {skip}\n{workflow}    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n        steps:\n          - run: cargo test\n"
    )
}

#[test]
fn a_runner_label_or_labels_at_either_level_are_valid() {
    for top in [
        "planner:\n  runs_on: ubuntu-24.04-arm\n",
        "planner:\n  runs_on: [self-hosted, linux]\n",
        // Words that only contain `mac` or `win` name no OS.
        "planner:\n  runs_on: [self-hosted, machine-1, winterfell]\n",
    ] {
        assert_eq!(
            validate(&config(top, "planner", "")),
            (true, vec![]),
            "{top}"
        );
    }
    let workflow = "    planner:\n      runs_on: blacksmith-4vcpu-ubuntu-2404\n";
    assert_eq!(validate(&config("", "planner", workflow)), (true, vec![]));
}

#[test]
fn a_runner_the_planner_cant_hash_on_is_refused() {
    let cases = [
        ("windows-latest", "Windows"),
        ("[self-hosted, Windows]", "Windows"),
        ("macos-15", "macOS"),
        ("[self-hosted, macOS]", "macOS"),
        ("self-hosted-macos-arm64", "macOS"),
        ("[self-hosted, mac-mini]", "macOS"),
        ("osx-arm64", "macOS"),
        ("[self-hosted, Darwin]", "macOS"),
        ("self-hosted-windows", "Windows"),
        ("[self-hosted, win64]", "Windows"),
        ("'${{ vars.RUNNER }}'", "expression"),
        ("ubuntu:24.04", "container image"),
    ];
    for (runs_on, says) in cases {
        let (top, workflow) = (
            format!("planner:\n  runs_on: {runs_on}\n"),
            format!("    planner:\n      runs_on: {runs_on}\n"),
        );
        let (ok, errors) = validate(&config(&top, "planner", ""));
        assert!(!ok, "{runs_on}");
        assert_eq!(errors.len(), 1, "{runs_on}: {errors:?}");
        let (code, path, message) = &errors[0];
        assert_eq!(code, "invalid_planner_runner", "{runs_on}");
        assert_eq!(path, "planner.runs_on");
        assert!(message.contains(says), "{runs_on}: {message}");

        let (ok, errors) = validate(&config("", "planner", &workflow));
        assert!(!ok, "{runs_on}");
        assert_eq!(errors[0].1, "workflows.ci.planner.runs_on", "{errors:?}");
    }
}

#[test]
fn a_planner_setting_nothing_uses_is_refused() {
    let (ok, errors) = validate(&config(
        "planner:\n  runs_on: ubuntu-24.04-arm\n",
        "in_job",
        "",
    ));
    assert!(!ok);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].0, "unused_planner");
    assert_eq!(errors[0].1, "planner");

    let workflow = "    planner:\n      runs_on: ubuntu-24.04-arm\n";
    let (ok, errors) = validate(&config("", "in_job", workflow));
    assert!(!ok);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].0, "unused_planner");
    assert_eq!(errors[0].1, "workflows.ci.planner");
}

#[test]
fn a_misspelt_key_says_what_to_write() {
    let (ok, errors) = validate(&config("planner:\n  runs-on: macos-15\n", "planner", ""));
    assert!(!ok);
    let (code, _, message) = &errors[0];
    assert_eq!(code, "unknown_key", "{errors:?}");
    assert!(message.contains("runs_on"), "{message}");
}
