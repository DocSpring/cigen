//! `skip: planner | in_job`: a workflow's planner (GitHub Actions only), and a job's way out of
//! it. Mistakes are config errors that say what to write.

use crate::support;

use serde_json::Value;
use tempfile::tempdir;

/// `cigen validate --format json` on a `cigen.yml`: whether it passed, and each error's
/// `(path, message)`.
fn validate(config: &str) -> (bool, Vec<(String, String)>) {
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
                path.join("."),
                error["message"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    (output.status.success(), errors)
}

fn config(provider: &str, workflow_skip: &str, job_skip: &str) -> String {
    format!(
        "provider: {provider}\nworkflows:\n  ci:\n    {workflow_skip}\n    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n        {job_skip}\n        steps:\n          - run: cargo test\n"
    )
}

#[test]
fn a_planner_workflow_and_a_job_leaving_it_are_valid() {
    assert_eq!(
        validate(&config("github", "skip: planner", "skip: in_job")),
        (true, vec![])
    );
    assert_eq!(
        validate(&config("github", "skip: in_job", "")),
        (true, vec![])
    );
    assert_eq!(
        validate(&config("[github, circleci]", "skip: planner", "")),
        (true, vec![])
    );
}

#[test]
fn a_job_cant_join_a_planner_its_workflow_doesnt_have() {
    let (valid, errors) = validate(&config("github", "", "skip: planner"));
    assert!(!valid);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].0, "workflows.ci.jobs.test.skip");
    assert!(
        errors[0].1.contains("its workflow `ci` has no planner"),
        "{errors:?}"
    );
}

#[test]
fn a_planner_needs_github_and_a_known_mode() {
    let (valid, errors) = validate(&config("circleci", "skip: planner", ""));
    assert!(!valid);
    assert_eq!(errors[0].0, "workflows.ci.skip", "{errors:?}");

    let (valid, errors) = validate(&config("github", "skip: plan", ""));
    assert!(!valid);
    assert!(errors[0].1.contains("plan"), "{errors:?}");
}
