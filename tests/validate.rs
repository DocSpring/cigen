//! `cigen validate`: every problem in a config, as text or as JSON fields, and `generate`
//! reporting them the same way.

mod support;

use serde_json::Value;
use std::fs;
use std::path::Path;
use tempfile::{TempDir, tempdir};

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A split config with three independent mistakes: a typo in one job, and a typo in an input
/// group and in `needs` in another.
fn broken_project() -> TempDir {
    let dir = tempdir().unwrap();
    let cigen = dir.path().join(".cigen");
    write(
        &cigen.join("config.yml"),
        "provider: github\ninput_groups:\n  rust: ['src/**']\n",
    );
    write(&dir.path().join("src/lib.rs"), "");
    write(
        &cigen.join("workflows/ci/jobs/lint.yml"),
        "stpes:\n  - run: cargo clippy\n",
    );
    write(
        &cigen.join("workflows/ci/jobs/test.yml"),
        "needs: [lint, buidl]\ninputs: ['@rusty']\nsteps:\n  - run: cargo test\n",
    );
    write(
        &cigen.join("workflows/ci/jobs/build.yml"),
        "steps:\n  - run: cargo build\n",
    );
    dir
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

#[test]
fn json_errors_carry_file_path_message_and_suggestion_as_fields() {
    let dir = broken_project();
    let (success, report) = validate_json(dir.path());
    assert!(!success, "a broken config exits non-zero");
    assert_eq!(report["valid"], false);
    assert_eq!(report["config"], ".cigen");
    let errors = report["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 3, "{report:#}");

    assert_eq!(errors[0]["file"], ".cigen/workflows/ci/jobs/lint.yml");
    assert_eq!(
        errors[0]["path"],
        serde_json::json!(["workflows", "ci", "jobs", "lint", "stpes"])
    );
    assert_eq!(errors[0]["message"], "unknown key `stpes`");
    assert_eq!(errors[0]["suggestion"], "did you mean `steps`?");
    assert_eq!(errors[0]["line"], Value::Null);

    assert_eq!(errors[1]["file"], ".cigen/workflows/ci/jobs/test.yml");
    assert_eq!(errors[1]["suggestion"], "did you mean `@rust`?");
    // `lint` failed to parse, but it exists: only `buidl` is reported.
    assert_eq!(
        errors[2]["message"],
        "job `test` needs `buidl`, which isn't a job"
    );
    assert_eq!(errors[2]["suggestion"], "did you mean `build`?");
}

#[test]
fn a_valid_config_passes() {
    let dir = broken_project();
    let jobs = dir.path().join(".cigen/workflows/ci/jobs");
    // `lint` and `build` have inputs, so `test`, which needs them, can skip: a need that always
    // runs would give a `job_never_skips` warning.
    for job in ["lint", "build"] {
        write(
            &jobs.join(format!("{job}.yml")),
            "inputs: ['@rust']\nsteps:\n  - run: cargo clippy\n",
        );
    }
    write(
        &jobs.join("test.yml"),
        "needs: [lint, build]\ninputs: ['@rust']\nsteps:\n  - run: cargo test\n",
    );
    let (success, report) = validate_json(dir.path());
    assert!(success);
    assert_eq!(
        report,
        serde_json::json!({ "valid": true, "config": ".cigen", "errors": [], "warnings": [] })
    );

    let output = support::cigen()
        .current_dir(dir.path())
        .arg("validate")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        ".cigen is valid: 3 job(s) in 1 workflow(s).\n"
    );
}

#[test]
fn yaml_syntax_errors_name_the_line() {
    let dir = tempdir().unwrap();
    write(
        &dir.path().join("cigen.yml"),
        "provider: github\nworkflows:\n  ci: [\n",
    );
    let (success, report) = validate_json(dir.path());
    assert!(!success);
    let error = &report["errors"][0];
    assert_eq!(error["file"], "cigen.yml");
    assert!(error["line"].as_u64().is_some(), "{report:#}");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .starts_with("invalid YAML")
    );
}

#[test]
fn a_missing_config_is_reported_as_data_too() {
    let dir = tempdir().unwrap();
    let (success, report) = validate_json(dir.path());
    assert!(!success);
    assert_eq!(report["config"], Value::Null);
    assert!(
        report["errors"][0]["suggestion"]
            .as_str()
            .unwrap()
            .contains("cigen.yml")
    );
}

#[test]
fn validate_and_generate_print_the_same_errors() {
    let dir = broken_project();
    let stderr = |args: &[&str]| {
        let output = support::cigen()
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    let validate = stderr(&["validate"]);
    assert!(
        validate.contains(
            "error: .cigen/workflows/ci/jobs/lint.yml (at workflows.ci.jobs.lint.stpes): \
             unknown key `stpes`\n  help: did you mean `steps`?\n"
        ),
        "{validate}"
    );
    assert!(
        validate.contains("The config has 3 problems."),
        "{validate}"
    );
    assert_eq!(stderr(&["generate"]), validate);
    assert_eq!(stderr(&["hash", "--job", "test"]), validate);
}

#[test]
fn job_ids_starting_with_cigen_are_reserved() {
    let dir = tempdir().unwrap();
    write(
        &dir.path().join("cigen.yml"),
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      cigen_gate_smoke:\n        steps: [{ run: make smoke }]\n      build/cigen_x:\n        steps: [{ run: make }]\n",
    );
    let (valid, report) = validate_json(dir.path());
    assert!(!valid, "{report}");
    let messages: Vec<String> = report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| format!("{} / {}", error["message"], error["suggestion"]))
        .collect();
    assert_eq!(messages.len(), 2, "{messages:?}");
    for message in &messages {
        assert!(message.contains("starts with `cigen_`"), "{message}");
        assert!(message.contains("reserved"), "{message}");
    }
}

#[test]
fn module_mistakes_are_config_errors_with_their_place_and_fix() {
    let dir = tempdir().unwrap();
    let cigen = dir.path().join(".cigen");
    write(&cigen.join("config.yml"), "provider: github\n");
    write(&dir.path().join("Cargo.toml"), "[package]\nname = \"x\"\n");
    write(
        &cigen.join("workflows/ci/jobs/typo.yml"),
        "modules: [rsut]\nsteps:\n  - run: cargo test\n",
    );
    write(
        &cigen.join("workflows/ci/jobs/param.yml"),
        "modules:\n  - rust: { component: [clippy] }\nsteps:\n  - run: cargo clippy\n",
    );
    write(
        &cigen.join("workflows/ci/jobs/project.yml"),
        "modules:\n  - rust: { path: web }\nsteps:\n  - run: cargo test\n",
    );
    write(
        &cigen.join("workflows/ci/jobs/twice.yml"),
        "modules: [rust, rust]\nsteps:\n  - run: cargo test\n",
    );
    std::fs::create_dir_all(dir.path().join("web")).unwrap();
    let (success, report) = validate_json(dir.path());
    assert!(!success);
    let errors = report["errors"].as_array().unwrap();
    let by_job = |job: &str| {
        errors
            .iter()
            .find(|error| error["path"][3] == job)
            .unwrap_or_else(|| panic!("no error for `{job}`: {report:#}"))
    };

    let typo = by_job("typo");
    assert_eq!(typo["file"], ".cigen/workflows/ci/jobs/typo.yml");
    assert_eq!(
        typo["path"],
        serde_json::json!(["workflows", "ci", "jobs", "typo", "modules", "0"])
    );
    assert_eq!(typo["message"], "there's no module named `rsut`");
    assert_eq!(typo["suggestion"], "did you mean `rust`?");

    let param = by_job("param");
    assert_eq!(
        param["path"],
        serde_json::json!([
            "workflows",
            "ci",
            "jobs",
            "param",
            "modules",
            "0",
            "rust",
            "component"
        ])
    );
    assert_eq!(param["message"], "unknown parameter `component`");
    assert_eq!(param["suggestion"], "did you mean `components`?");

    let project = by_job("project");
    assert_eq!(project["message"], "there's no `Cargo.toml` in `web`");
    assert_eq!(project["suggestion"], "set `path:` to the workspace root");

    let twice = by_job("twice");
    assert_eq!(
        twice["path"],
        serde_json::json!(["workflows", "ci", "jobs", "twice", "modules", "1"])
    );
    assert_eq!(twice["message"], "`rust` is listed twice with `path: .`");
    assert_eq!(errors.len(), 4, "{report:#}");
}
