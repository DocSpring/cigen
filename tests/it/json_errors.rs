//! A command run with `--format json` prints its errors as JSON on stdout, each with a stable
//! code, its location and its fix; text output is unchanged.

use crate::support;

use serde_json::Value;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Runs cigen in `dir`, and returns whether it succeeded, its stdout as JSON and its stderr.
fn run_json(dir: &Path, args: &[&str]) -> (bool, Value, String) {
    let output = support::cigen()
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!("{args:?} printed no JSON ({error}):\n{stdout}");
    });
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    (output.status.success(), json, stderr)
}

/// A config with a typo in a job's key.
fn typo_project() -> tempfile::TempDir {
    let dir = tempdir().unwrap();
    write(
        &dir.path().join("cigen.yml"),
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        stpes:\n          - run: make test\n",
    );
    dir
}

#[test]
fn every_command_with_json_output_prints_config_errors_as_json() {
    let dir = typo_project();
    for args in [
        &["generate", "--format", "json"][..],
        &["explain", "test", "--format", "json"],
        &["plan", "--format", "json"],
        &["expand", "--format", "json"],
    ] {
        let (success, json, stderr) = run_json(dir.path(), args);
        assert!(!success, "{args:?}");
        assert_eq!(stderr, "", "{args:?}");
        let errors = json["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{args:?}: {json}");
        let error = &errors[0];
        assert_eq!(error["code"], "unknown_key", "{args:?}");
        assert_eq!(error["file"], "cigen.yml", "{args:?}");
        assert_eq!(
            error["path"],
            serde_json::json!(["workflows", "ci", "jobs", "test", "stpes"]),
            "{args:?}"
        );
        assert!(
            error["suggestion"].as_str().unwrap().contains("steps"),
            "{args:?}: {error}"
        );
    }
}

#[test]
fn a_missing_config_has_its_own_code() {
    let dir = tempdir().unwrap();
    let (success, json, _) = run_json(dir.path(), &["generate", "--format", "json"]);
    assert!(!success);
    assert_eq!(json["errors"][0]["code"], "config_not_found");
}

#[test]
fn a_failure_that_isnt_the_configs_has_the_code_error() {
    let dir = tempdir().unwrap();
    write(
        &dir.path().join("cigen.yml"),
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        steps:\n          - run: make test\n",
    );
    let no_plugins = dir.path().join("no-plugins");
    fs::create_dir(&no_plugins).unwrap();
    let output = support::cigen()
        .current_dir(dir.path())
        .env("CIGEN_PLUGIN_DIR", &no_plugins)
        .args(["generate", "--format", "json"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    let error = &json["errors"][0];
    assert_eq!(error["code"], "error", "{json}");
    assert!(!error["message"].as_str().unwrap().is_empty());
}

#[test]
fn generate_as_json_prints_the_files_it_wrote_and_its_warnings() {
    let dir = tempdir().unwrap();
    write(
        &dir.path().join("cigen.yml"),
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        steps:\n          - run: make test\n",
    );
    let (success, json, _) = run_json(dir.path(), &["generate", "--format", "json"]);
    assert!(success, "{json}");
    let files: Vec<&str> = json["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file.as_str().unwrap())
        .collect();
    assert!(files.contains(&".github/workflows/ci.yml"), "{files:?}");
    assert!(dir.path().join(".github/workflows/ci.yml").is_file());
    assert_eq!(json["warnings"], serde_json::json!([]));
}

#[test]
fn text_output_keeps_errors_on_stderr() {
    let dir = typo_project();
    let output = support::cigen()
        .current_dir(dir.path())
        .args(["generate"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("error: cigen.yml (at workflows.ci.jobs.test.stpes): "),
        "{stderr}"
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("errors"));
}

#[test]
fn a_provider_error_keeps_the_providers_code_and_message() {
    let dir = tempdir().unwrap();
    write(
        &dir.path().join("cigen.yml"),
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        steps:\n          - bogus: make\n",
    );
    let (success, json, _) = run_json(dir.path(), &["generate", "--format", "json"]);
    assert!(!success);
    let error = &json["errors"][0];
    assert_eq!(error["code"], "provider_error", "{json}");
    assert!(
        !error["provider_code"].as_str().unwrap().is_empty(),
        "{json}"
    );
    assert!(
        error["message"].as_str().unwrap().contains("bogus"),
        "{json}"
    );
}

#[test]
fn an_unknown_module_has_its_code_and_the_closest_name() {
    let dir = tempdir().unwrap();
    let (success, json, _) = run_json(dir.path(), &["modules", "show", "rsut", "--format", "json"]);
    assert!(!success);
    let error = &json["errors"][0];
    assert_eq!(error["code"], "unknown_module", "{json}");
    assert_eq!(error["suggestion"], "did you mean `rust`?", "{json}");
}
