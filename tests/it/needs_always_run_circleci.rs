//! On CircleCI, as on GitHub (`tests/it/needs_always_run.rs`): a job that needs a job without
//! `inputs` gets no pass flow, and an approval job (`type: approval`, no steps) doesn't count as
//! one: the jobs after it keep theirs, unless a job without inputs comes before it.

use crate::support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

const BUILD: &str = "      build:\n        image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          - run: make build\n";
const FETCH: &str =
    "      fetch:\n        image: cimg/base:current\n        steps:\n          - run: make fetch\n";
const HOLD: &str =
    "      hold:\n        needs: [NEED]\n        circleci:\n          type: approval\n";
const DEPLOY: &str = "      deploy:\n        image: cimg/base:current\n        needs: [NEED]\n        inputs: ['deploy/**']\n        steps:\n          - run: make deploy\n";

/// Whether job `job` in the generated main config hashes itself (`cigen hash`).
fn hashes(jobs: &str, job: &str) -> bool {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!("provider: circleci\nworkflows:\n  ci:\n    jobs:\n{jobs}"),
    )
    .write("src/a", "a")
    .write("deploy/a", "a");
    support::cigen()
        .args(["generate", "--config", "cigen.yml"])
        .current_dir(repo.path())
        .assert()
        .success();
    let main = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    let main: Value = serde_yaml::from_str(&main).unwrap();
    let definition = &main["jobs"][job];
    assert!(!definition.is_null(), "no job `{job}`:\n{main:?}");
    serde_yaml::to_string(definition)
        .unwrap()
        .contains("cigen hash")
}

#[test]
fn a_job_whose_need_has_no_inputs_gets_no_pass_flow() {
    let jobs = format!("{FETCH}{}", DEPLOY.replace("NEED", "fetch"));
    assert!(!hashes(&jobs, "deploy"));
    let jobs = format!("{BUILD}{}", DEPLOY.replace("NEED", "build"));
    assert!(hashes(&jobs, "deploy"));
}

#[test]
fn an_approval_job_passes_its_needs_through() {
    let jobs = format!(
        "{BUILD}{}{}",
        HOLD.replace("NEED", "build"),
        DEPLOY.replace("NEED", "hold")
    );
    assert!(hashes(&jobs, "deploy"));

    // A job without inputs before the approval still makes `deploy` run.
    let jobs = format!(
        "{FETCH}{}{}",
        HOLD.replace("NEED", "fetch"),
        DEPLOY.replace("NEED", "hold")
    );
    assert!(!hashes(&jobs, "deploy"));
}
