//! `cigen validate` expands every job's modules for each provider, as `generate` does, so a
//! config that `generate` would reject never validates.

use crate::support;

use serde_json::Value;
use std::fs;
use std::path::Path;
use tempfile::{TempDir, tempdir};

fn project(files: &[(&str, &str)]) -> TempDir {
    let dir = tempdir().unwrap();
    for (path, text) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

fn stderr(dir: &Path, args: &[&str]) -> String {
    let output = support::cigen()
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        !output.status.success(),
        "`cigen {}` passed",
        args.join(" ")
    );
    String::from_utf8(output.stderr).unwrap()
}

/// The one error `validate` reports, after checking `generate` prints the same.
fn only_error(dir: &Path) -> Value {
    let text = stderr(dir, &["validate"]);
    assert_eq!(stderr(dir, &["generate"]), text);
    let output = support::cigen()
        .current_dir(dir)
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let errors = report["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1, "{report:#}");
    errors[0].clone()
}

fn path(parts: &[&str]) -> Value {
    serde_json::json!(parts)
}

#[test]
fn a_module_that_fails_for_one_provider_is_a_config_error() {
    // The default image is a runner label, which leaves CircleCI nothing to run services beside.
    let dir = project(&[
        (".cigen/config.yml", "provider: [github, circleci]\n"),
        (
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - services: { redis: '7.4' }\nsteps:\n  - run: make test\n",
        ),
    ]);
    let error = only_error(dir.path());
    assert_eq!(
        error["path"],
        path(&["workflows", "ci", "jobs", "test", "modules", "0"])
    );
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("services run beside the job's own container"),
        "{error:#}"
    );
}

#[test]
fn two_jobs_whose_modules_add_different_services_of_one_name_is_a_config_error() {
    let dir = project(&[
        (".cigen/config.yml", "provider: github\n"),
        (
            ".cigen/workflows/ci/jobs/a.yml",
            "modules:\n  - services: { redis: '7.4' }\nsteps:\n  - run: make a\n",
        ),
        (
            ".cigen/workflows/ci/jobs/b.yml",
            "modules:\n  - services: { redis: '7.2' }\nsteps:\n  - run: make b\n",
        ),
    ]);
    let error = only_error(dir.path());
    assert_eq!(error["file"], ".cigen/workflows/ci/jobs/b.yml");
    assert_eq!(
        error["path"],
        path(&["workflows", "ci", "jobs", "b", "modules", "0"])
    );
    assert_eq!(
        error["message"],
        "there's already a different service named `redis` (in the top-level `services`, or added by another job's module)"
    );
    assert_eq!(error["suggestion"], "give this one its own `name:`");
}

#[test]
fn a_module_service_that_differs_from_a_top_level_one_is_a_config_error() {
    let dir = project(&[
        (
            ".cigen/config.yml",
            "provider: github\nservices:\n  redis:\n    image: redis:7\n",
        ),
        (
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - services: { redis: '7.4' }\nsteps:\n  - run: make test\n",
        ),
    ]);
    let error = only_error(dir.path());
    assert_eq!(
        error["path"],
        path(&["workflows", "ci", "jobs", "test", "modules", "0"])
    );
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("already a different service named `redis`"),
        "{error:#}"
    );
}

#[test]
fn a_module_listed_before_the_one_it_needs_is_a_config_error() {
    let dir = project(&[
        (".cigen/config.yml", "provider: github\n"),
        (
            "package.json",
            "{\"devDependencies\": {\"@playwright/test\": \"1.49.0\"}}",
        ),
        ("package-lock.json", "{}"),
        (".nvmrc", "22\n"),
        (
            ".cigen/workflows/ci/jobs/e2e.yml",
            "modules: [playwright, node]\nsteps:\n  - run: npx playwright test\n",
        ),
    ]);
    let error = only_error(dir.path());
    assert_eq!(
        error["path"],
        path(&["workflows", "ci", "jobs", "e2e", "modules", "0"])
    );
    assert_eq!(error["message"], "it needs the `node` module");
    assert_eq!(
        error["suggestion"],
        "list `node` before it in the job's `modules:`"
    );
}

#[test]
fn modules_that_expand_cleanly_still_validate() {
    let dir = project(&[
        (".cigen/config.yml", "provider: [github, circleci]\n"),
        (
            ".cigen/workflows/ci/jobs/a.yml",
            "image: cimg/base:current\nmodules:\n  - services: { redis: '7.4' }\nsteps:\n  - run: make a\n",
        ),
        (
            ".cigen/workflows/ci/jobs/b.yml",
            "image: cimg/base:current\nmodules:\n  - services: { redis: '7.4' }\nsteps:\n  - run: make b\n",
        ),
    ]);
    let output = support::cigen()
        .current_dir(dir.path())
        .arg("validate")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
