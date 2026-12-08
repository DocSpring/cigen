//! Which jobs run in a branch pipeline and in a tag pipeline.
use super::order;

fn run(workflow: &str, branch: &str, tag: &str) -> anyhow::Result<Vec<String>> {
    let yaml: serde_yaml::Value = serde_yaml::from_str(workflow).unwrap();
    let workflow = super::super::workflow_config::workflow(&yaml).unwrap();
    Ok(order(&workflow, branch, tag)?
        .into_iter()
        .map(|entry| entry.name.clone())
        .collect())
}

const TAGGED: &str = "
jobs:
  - build:
      filters: { tags: { only: /.*/ } }
  - test:
      requires: [build]
      filters: { tags: { only: /.*/ } }
  - lint
  - release:
      requires: [test]
      filters: { tags: { only: /v.*/ }, branches: { ignore: main } }
";

#[test]
fn a_tag_pipeline_runs_only_the_jobs_whose_tag_filters_take_the_tag() {
    assert_eq!(
        run(TAGGED, "", "v1.2.3+build/x").unwrap(),
        ["build", "test", "release"]
    );
    // `release`'s filter doesn't take `nightly`; nothing without a tag filter runs.
    assert_eq!(run(TAGGED, "", "nightly").unwrap(), ["build", "test"]);
}

#[test]
fn a_branch_pipeline_ignores_the_tag_filters() {
    assert_eq!(
        run(TAGGED, "feature", "").unwrap(),
        ["build", "lint", "test", "release"]
    );
    assert_eq!(run(TAGGED, "main", "").unwrap(), ["build", "lint", "test"]);
}

#[test]
fn a_job_a_tag_runs_needs_tag_filters_on_every_job_it_requires() {
    let workflow = "
jobs:
  - build
  - test:
      requires: [build]
      filters: { tags: { only: /.*/ } }
";
    let error = run(workflow, "", "v1").unwrap_err().to_string();
    assert!(
        error
            .contains("`test` runs for the tag `v1` but requires `build`, which has no tag filter"),
        "{error}"
    );
    // A branch pipeline doesn't care.
    assert_eq!(run(workflow, "main", "").unwrap(), ["build", "test"]);
}
