//! `cigen validate` checks a cigen `matrix:` job once per entry, with the entry's values in its
//! modules and steps, so a value a module refuses is a config error, as a literal one is.

use crate::support;

use serde_json::Value;
use std::fs;
use std::path::Path;
use tempfile::{TempDir, tempdir};

fn project(job: &str) -> TempDir {
    let dir = tempdir().unwrap();
    for (path, text) in [
        (".cigen/config.yml", "provider: github\n"),
        (".cigen/workflows/ci/jobs/test.yml", job),
        ("Cargo.toml", "[package]\nname = \"x\"\n"),
    ] {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

fn errors(dir: &Path) -> Vec<Value> {
    let output = support::cigen()
        .current_dir(dir)
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    report["errors"].as_array().unwrap().clone()
}

#[test]
fn each_entry_is_validated_like_a_literal_value() {
    let dir = project(
        "matrix:\n  rust: [stable, 'be ta']\nmodules:\n  - rust: { toolchain: '${{ matrix.rust }}' }\nsteps:\n  - run: cargo test\n",
    );
    let errors = errors(dir.path());
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(
        errors[0]["path"],
        serde_json::json!(["workflows", "ci", "jobs", "test", "modules", "0", "rust"])
    );
    let message = errors[0]["message"].as_str().unwrap();
    assert!(message.contains("`toolchain: be ta`"), "{message}");
}

#[test]
fn valid_entries_pass() {
    let dir = project(
        "matrix:\n  rust: [stable, '1.90']\nmodules:\n  - rust: { toolchain: '${{ matrix.rust }}' }\nsteps:\n  - run: cargo test\n",
    );
    assert_eq!(errors(dir.path()), Vec::<Value>::new());
}

#[test]
fn a_key_the_matrix_doesnt_have_is_an_error() {
    let dir = project("matrix:\n  rust: [stable]\nsteps:\n  - run: echo ${{ matrix.os }}\n");
    let errors = errors(dir.path());
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(
        errors[0]["path"],
        serde_json::json!(["workflows", "ci", "jobs", "test"])
    );
    let message = errors[0]["message"].as_str().unwrap();
    assert!(
        message.contains("`${{ matrix.os }}` names no key of the job's `matrix:`"),
        "{message}"
    );
    assert_eq!(errors[0]["suggestion"], "its keys are rust");
}

#[test]
fn a_cigen_matrix_and_a_github_strategy_together_are_an_error() {
    let dir = project(
        "matrix:\n  rust: [stable]\ngithub:\n  strategy:\n    matrix:\n      os: [ubuntu-latest]\nsteps:\n  - run: cargo test\n",
    );
    let errors = errors(dir.path());
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(
        errors[0]["message"],
        "job `test` has both a cigen `matrix:` and a GitHub `strategy`"
    );
}
