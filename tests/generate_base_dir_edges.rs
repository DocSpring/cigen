//! The edges of `cigen generate --base-dir` (#421's review): a config outside the project that
//! CI's `cigen hash` would never load, the header's regenerate line, a config linked from outside,
//! and a path a generated command can't name. `validate` predicts each, as it predicts generate.

mod support;

use serde_json::Value;
use std::path::Path;
use support::fixture_repo::FixtureRepo;

/// A config whose `build` job hashes `inputs` and runs `run`.
fn config(inputs: &str, run: &str) -> String {
    format!(
        "provider: github
workflows:
  ci:
    jobs:
      build:
        image: ubuntu-latest
        inputs: {inputs}
        steps: [{{ run: {run} }}]
"
    )
}

fn cigen(dir: &Path, args: &[&str]) -> std::process::Output {
    support::cigen()
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn said(output: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn warning_codes(report: &Value) -> Vec<String> {
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|warning| warning["code"].as_str().unwrap().to_string())
        .collect()
}

/// An outside `cigen.yml` in a project with its own: CI's `cigen hash --base-dir .` would load
/// the project's config and hash its inputs, so a change only the outside config names would
/// skip the job. generate and validate refuse it, naming the config CI would load.
#[test]
fn an_outside_config_the_projects_own_would_shadow_is_refused() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("['src/**']", "make test"))
        .write("src/a.txt", "a\n")
        .write("lib/l.txt", "l\n");
    repo.commit("initial");
    let trial = tempfile::tempdir().unwrap();
    let outside = trial.path().join("cigen.yml");
    std::fs::write(&outside, config("['src/**', 'lib/**']", "make test-lib")).unwrap();
    let args = ["--config", outside.to_str().unwrap(), "--base-dir", "."];
    for command in ["generate", "validate"] {
        let output = cigen(repo.path(), &[&[command][..], &args[..]].concat());
        assert!(!output.status.success(), "{command}: {}", said(&output));
        let said = said(&output);
        assert!(said.contains("would load"), "{command}: {said}");
        assert!(said.contains("cigen.yml"), "{command}: {said}");
    }
    let workflow = repo.path().join(".github/workflows/ci.yml");
    assert!(!workflow.exists(), "nothing is written");
}

/// The header's regenerate line runs from the project root, so a config in a folder of the
/// project keeps `--base-dir .`, as `--check`'s fix command does.
#[test]
fn the_regenerate_line_keeps_the_project() {
    let repo = FixtureRepo::new();
    repo.write("ci/cigen.yml", &config("['src/**']", "make"))
        .write("src/a.txt", "a\n");
    repo.commit("initial");
    let output = cigen(
        repo.path(),
        &["generate", "--config", "ci/cigen.yml", "--base-dir", "."],
    );
    assert!(output.status.success(), "{}", said(&output));
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(
        workflow.contains("# Regenerate with: cigen generate --config ci/cigen.yml --base-dir .\n"),
        "{workflow}"
    );
}

/// A config in the project that links outside it: CI's checkout has the link and not the
/// config, so generate and validate warn.
#[cfg(unix)]
#[test]
fn a_config_linked_from_outside_is_a_warning() {
    let repo = FixtureRepo::new();
    repo.write("src/a.txt", "a\n");
    let shared = tempfile::tempdir().unwrap();
    std::fs::write(
        shared.path().join("shared.yml"),
        config("['src/**']", "make"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        shared.path().join("shared.yml"),
        repo.path().join("ci-link.yml"),
    )
    .unwrap();
    repo.commit("initial");
    for command in ["generate", "validate"] {
        let output = cigen(
            repo.path(),
            &[
                command,
                "--format",
                "json",
                "--config",
                "ci-link.yml",
                "--base-dir",
                ".",
            ],
        );
        assert!(output.status.success(), "{command}: {}", said(&output));
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(
            warning_codes(&report).contains(&"config_outside_base_dir".to_string()),
            "{command}: {report:#}"
        );
    }
}

/// A folder a generated command can't name: validate refuses it as generate does, and the
/// message blames the path, not the file's name.
#[test]
fn a_config_path_a_command_cant_name_is_refused_by_both() {
    let repo = FixtureRepo::new();
    repo.write("my ci/cigen.yml", &config("['src/**']", "make"))
        .write("src/a.txt", "a\n");
    repo.commit("initial");
    for command in ["generate", "validate"] {
        let output = cigen(
            repo.path(),
            &[command, "--config", "my ci/cigen.yml", "--base-dir", "."],
        );
        assert!(!output.status.success(), "{command}: {}", said(&output));
        let said = said(&output);
        assert!(said.contains("`my ci/cigen.yml`"), "{command}: {said}");
        assert!(
            !said.contains("rename it to cigen.yml"),
            "{command}: {said}"
        );
    }
}
