//! `cigen validate` reports every unknown key in a part of the config in one run, not only the
//! first (issue #61).

use crate::support;

use serde_json::Value;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn validate_json(dir: &Path) -> (bool, Value) {
    let output = support::cigen()
        .current_dir(dir)
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    (output.status.success(), report)
}

/// The paths and suggestions of the errors in a report, in order.
fn paths_and_suggestions(report: &Value) -> Vec<(String, String)> {
    report["errors"]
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
            let suggestion = error["suggestion"].as_str().unwrap_or_default();
            (path.join("."), suggestion.to_string())
        })
        .collect()
}

#[test]
fn every_unknown_key_is_reported_in_one_run() {
    // Issue #61: serde stops at the first unknown key, so each fix used to reveal the next.
    let dir = tempdir().unwrap();
    write(
        &dir.path().join("cigen.yml"),
        "provider: github\n\
         providers: [github]\n\
         outptu: x\n\
         workflows:\n\
         \x20 ci:\n\
         \x20   on: push\n\
         \x20   concurency: 1\n\
         \x20   jobs:\n\
         \x20     test:\n\
         \x20       image: rust:1.90\n\
         \x20       requires: [build]\n\
         \x20       runs-on: ubuntu-latest\n\
         \x20       stpes:\n\
         \x20         - run: cargo test\n",
    );
    let (success, report) = validate_json(dir.path());
    assert!(!success);
    let found = paths_and_suggestions(&report);
    let expected = [
        (
            "providers",
            "use `provider: github` or `provider: [github, circleci]`.",
        ),
        ("outptu", ""),
        (
            "workflows.ci.on",
            "it's GitHub Actions-only: move it into a `github:` block.",
        ),
        ("workflows.ci.concurency", ""),
        (
            "workflows.ci.jobs.test.requires",
            "`requires` is now `needs`.",
        ),
        (
            "workflows.ci.jobs.test.runs-on",
            "set the runner or container image with `image:`.",
        ),
        ("workflows.ci.jobs.test.stpes", "did you mean `steps`?"),
    ];
    assert_eq!(found.len(), expected.len(), "{report:#}");
    for ((path, suggestion), (want_path, want_suggestion)) in found.iter().zip(expected) {
        assert_eq!(path, want_path, "{report:#}");
        // A suggestion listing every valid key is long; check only that there is one.
        if want_suggestion.is_empty() {
            assert!(suggestion.starts_with("valid keys here: "), "{report:#}");
        } else {
            assert_eq!(suggestion, want_suggestion, "{report:#}");
        }
    }
}

#[test]
fn another_problem_beside_unknown_keys_is_reported_too() {
    let dir = tempdir().unwrap();
    write(
        &dir.path().join("cigen.yml"),
        "provider: github\n\
         workflows:\n\
         \x20 ci:\n\
         \x20   jobs:\n\
         \x20     test:\n\
         \x20       requires: [build]\n\
         \x20       steps: cargo test\n",
    );
    let (success, report) = validate_json(dir.path());
    assert!(!success);
    let errors = report["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 2, "{report:#}");
    assert_eq!(errors[0]["message"], "unknown key `requires`");
    assert_eq!(
        errors[1]["message"],
        "invalid type: string \"cargo test\", expected a sequence"
    );
}
