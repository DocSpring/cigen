//! #578: a job's `github:` block is passed through, so `github: { needs: [cigen_gate_ci] }`
//! reached the generated workflow, where the gate needs every job, this one included: GitHub
//! refused the whole file for the cycle, and `validate` didn't notice. A `github: { needs }`
//! entry naming a job cigen adds (`cigen_` and anything after) is now refused, as the job-level
//! `needs` refuses it.

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

fn project(github: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
             inputs: ['src/**']\n        steps:\n          - run: cargo build\n      mark:\n        \
             image: rust:latest\n        inputs: ['src/**']\n        github: {github}\n        steps:\n          \
             - run: echo done\n"
        ),
    )
    .write("src/main.rs", "fn main() {}\n");
    repo
}

/// `validate --format json`: whether it's valid, and its `unknown_need` errors.
fn validate(github: &str) -> (bool, Vec<Json>) {
    let repo = project(github);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    let errors = (report["errors"].as_array().unwrap().iter())
        .filter(|error| error["code"] == "unknown_need")
        .cloned()
        .collect();
    (report["valid"] == true, errors)
}

#[test]
fn a_github_needs_on_the_gate_is_refused_as_a_cycle() {
    let (valid, errors) = validate("{ needs: [build, cigen_gate_ci] }");
    assert!(!valid);
    assert_eq!(errors.len(), 1, "{errors:?}");
    let message = errors[0]["message"].as_str().unwrap();
    assert!(
        message.contains("job `mark`") && message.contains("`cigen_gate_ci`"),
        "{message}"
    );
    let suggestion = errors[0]["suggestion"].as_str().unwrap();
    assert!(
        suggestion.contains("gate needs every job") && suggestion.contains("cycle"),
        "{suggestion}"
    );
    // `generate` refuses it too, and writes no workflow.
    let repo = project("{ needs: [cigen_gate_ci] }");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert!(!repo.path().join(".github/workflows/ci.yml").exists());
}

#[test]
fn any_job_cigen_adds_is_refused_in_either_form() {
    for github in [
        "{ needs: cigen_plan }",
        "{ needs: [cigen_install] }",
        "{ needs: cigen_gate }",
    ] {
        let (valid, errors) = validate(github);
        assert!(!valid, "{github}");
        assert_eq!(errors.len(), 1, "{github}: {errors:?}");
    }
}

#[test]
fn a_github_needs_on_a_job_of_the_config_stays_valid() {
    let (valid, errors) = validate("{ needs: [build] }");
    assert!(valid, "{errors:?}");
}
