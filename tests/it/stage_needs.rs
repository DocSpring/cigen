//! `needs` with stage prefixing: a job needs the instances of a job in its own stage when there
//! are any, and otherwise every instance of that job in the other stages (an approval job in a
//! `review` stage needs the build of every region).

use crate::support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = r#"provider: github
workflows:
  ci:
    stage_prefix: true
    jobs:
      build:
        image: rust:latest
        matrix:
          - { stage: us }
          - { stage: eu }
        steps:
          - run: make build
      deploy:
        image: rust:latest
        needs: [build]
        matrix:
          - { stage: us }
          - { stage: eu }
        steps:
          - run: make deploy
      approve:
        image: rust:latest
        needs: [build]
        matrix:
          - { stage: review }
        steps:
          - run: echo approved
"#;

fn needs(workflow: &Value, job: &str) -> Vec<String> {
    workflow["jobs"][job]["needs"]
        .as_sequence()
        .unwrap_or_else(|| panic!("job {job} has no needs: {workflow:?}"))
        .iter()
        .map(|need| need.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_job_needs_its_own_stage_first_then_every_other_stage() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG);
    let output = support::cigen()
        .args(["generate"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();

    assert_eq!(needs(&workflow, "us_deploy"), ["us_build"]);
    assert_eq!(needs(&workflow, "eu_deploy"), ["eu_build"]);
    assert_eq!(needs(&workflow, "review_approve"), ["eu_build", "us_build"]);
}
