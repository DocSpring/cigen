//! `cigen validate` expands every job's modules for each provider, as `generate` does, so a
//! config that `generate` would reject never validates.

mod support;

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

/// `generate`'s workflow for the project, after `validate` passes.
fn generated(dir: &Path) -> String {
    for command in ["validate", "generate"] {
        let output = support::cigen()
            .current_dir(dir)
            .arg(command)
            .output()
            .unwrap();
        assert!(output.status.success(), "`cigen {command}`: {output:?}");
    }
    fs::read_to_string(dir.join(".github/workflows/ci.yml")).unwrap()
}

/// A module's service belongs to its job: two jobs each run the `redis` their module asks for.
#[test]
fn two_jobs_whose_modules_add_different_services_of_one_name_each_get_their_own() {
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
    let workflow = generated(dir.path());
    assert_eq!(workflow.matches("      redis:\n").count(), 2, "{workflow}");
    assert!(workflow.contains("image: redis:7.4"), "{workflow}");
    assert!(workflow.contains("image: redis:7.2"), "{workflow}");
    assert!(!workflow.contains("redis@"), "{workflow}");
}

/// Each entry of a `matrix:` is a job of its own, with the version its value names (#319).
#[test]
fn a_matrix_value_as_a_service_version_gives_each_entry_its_service() {
    let dir = project(&[(
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      migrate:\n        \
         image: ubuntu-latest\n        inputs: ['db/**']\n        \
         matrix:\n          postgres: ['14-alpine', '15-alpine']\n        \
         modules:\n          - services: { postgres: '${{ matrix.postgres }}' }\n        \
         steps:\n          - run: psql -c 'select 1'\n",
    )]);
    let workflow = generated(dir.path());
    assert_eq!(
        workflow.matches("      postgres:\n").count(),
        2,
        "{workflow}"
    );
    assert!(workflow.contains("image: postgres:14-alpine"), "{workflow}");
    assert!(workflow.contains("image: postgres:15-alpine"), "{workflow}");
    assert!(!workflow.contains("postgres@migrate"), "{workflow}");
}

/// A top-level name written like the key cigen keeps a job's module service under would run in
/// its place, unhashed: it's refused.
#[test]
fn a_top_level_service_name_with_an_at_is_refused() {
    let dir = project(&[
        (
            ".cigen/config.yml",
            "provider: github\nservices:\n  postgres@b:\n    image: postgres:9\n",
        ),
        (
            ".cigen/workflows/ci/jobs/b.yml",
            "modules:\n  - services: { postgres: '17' }\nsteps:\n  - run: make b\n",
        ),
    ]);
    let error = only_error(dir.path());
    assert_eq!(
        error["path"],
        path(&["services", "postgres@b"]),
        "{error:#}"
    );
    assert!(
        error["message"].as_str().unwrap().contains("holds an `@`"),
        "{error:#}"
    );
}

/// The top-level `redis` stays what the config says for the jobs that name it; a job whose
/// module adds one runs the module's.
#[test]
fn a_module_service_that_differs_from_a_top_level_one_is_the_jobs_own() {
    let dir = project(&[
        (
            ".cigen/config.yml",
            "provider: github\nservices:\n  redis:\n    image: redis:7\n",
        ),
        (
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - services: { redis: '7.4' }\nsteps:\n  - run: make test\n",
        ),
        (
            ".cigen/workflows/ci/jobs/other.yml",
            "services: [redis]\nsteps:\n  - run: make other\n",
        ),
    ]);
    let workflow = generated(dir.path());
    assert!(workflow.contains("image: redis:7.4"), "{workflow}");
    assert!(workflow.contains("image: redis:7\n"), "{workflow}");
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
