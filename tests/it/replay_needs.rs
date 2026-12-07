//! `cigen replay` hashes jobs exactly as CI does, so a job reruns when a job it `needs` would
//! have run, even though none of its own inputs changed. Counting it as skipped there would
//! overstate the savings with a skip CI never makes.

use crate::support;

use serde_json::Value;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = r#"provider: github
workflows:
  ci:
    jobs:
      build:
        image: ubuntu-latest
        inputs: ['src/**']
        steps:
          - run: cargo build
      deploy:
        image: ubuntu-latest
        needs: [build]
        inputs: ['deploy/**']
        steps:
          - run: ./deploy/run.sh
"#;

const DAY: i64 = 86_400;
const START: i64 = 1_767_225_600; // 2026-01-01

fn counts(report: &Value, job: &str) -> (u64, u64) {
    let job = &report["jobs"][job];
    (
        job["ran"].as_u64().expect("ran"),
        job["skipped"].as_u64().expect("skipped"),
    )
}

#[test]
fn a_job_runs_again_when_a_job_it_needs_changed() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("src/main.rs", "v1")
        .write("deploy/run.sh", "deploy")
        .write("README.md", "hello");
    repo.commit_at("c1: both run", START);
    repo.write("src/main.rs", "v2");
    repo.commit_at("c2: build's input changed: both run", START + DAY);
    repo.write("README.md", "hello again");
    repo.commit_at("c3: nothing either reads: both skip", START + 2 * DAY);

    let output = support::cigen()
        .args(["replay", "--last", "3", "--format", "json"])
        .current_dir(repo.path())
        .output()
        .expect("run cigen replay");
    assert!(
        output.status.success(),
        "cigen replay failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("replay prints JSON");

    assert_eq!(counts(&report, "build"), (2, 1));
    assert_eq!(
        counts(&report, "deploy"),
        (2, 1),
        "deploy needs build, so build's change on c2 must rerun it"
    );
}
