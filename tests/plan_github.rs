//! `cigen plan --github-hashes` and `--github-decide`, the GitHub planner job's two steps, run as
//! a planner would run them: outputs go to `$GITHUB_OUTPUT`, the reasons to the step summary.

mod support;

use std::collections::BTreeMap;
use support::fixture_repo::FixtureRepo;

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
         inputs: ['src/**']\n        steps:\n          - run: cargo build\n      test:\n        image: rust:latest\n        \
         needs: [build]\n        inputs: ['tests/**']\n        steps:\n          - run: cargo test\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tests/one.rs", "#[test]\nfn one() {}\n");
    repo.commit("initial");
    repo
}

/// Runs `cigen <args>` in the repo and returns what it wrote to `$GITHUB_OUTPUT`, its stdout and
/// its step summary.
fn run(repo: &FixtureRepo, args: &[&str]) -> (BTreeMap<String, String>, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("output");
    let summary = dir.path().join("summary");
    let mut cmd = support::cigen();
    cmd.current_dir(repo.path())
        .env("GITHUB_OUTPUT", &output)
        .env("GITHUB_STEP_SUMMARY", &summary)
        .args(args);
    let stdout = String::from_utf8(cmd.assert().success().get_output().stdout.clone()).unwrap();
    let outputs = std::fs::read_to_string(&output)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    (
        outputs,
        stdout,
        std::fs::read_to_string(&summary).unwrap_or_default(),
    )
}

fn own_hash(repo: &FixtureRepo, job: &str) -> String {
    let mut cmd = support::cigen();
    cmd.current_dir(repo.path())
        .env_remove("GITHUB_OUTPUT")
        .args(["hash", "--job", job]);
    let stdout = cmd.assert().success().get_output().stdout.clone();
    String::from_utf8(stdout).unwrap().trim().to_string()
}

#[test]
fn the_planners_hashes_are_the_ones_each_job_computes() {
    let repo = fixture();
    let (outputs, _, _) = run(
        &repo,
        &[
            "plan",
            "--github-hashes",
            "--github-job",
            "build:build",
            "--github-job",
            "test",
        ],
    );
    assert_eq!(outputs["hash_build"], own_hash(&repo, "build"));
    assert_eq!(outputs["hash_test"], own_hash(&repo, "test"));
}

#[test]
fn a_job_it_cant_hash_gets_a_hash_nothing_is_recorded_under() {
    let repo = fixture();
    let (outputs, stdout, _) = run(
        &repo,
        &[
            "plan",
            "--github-hashes",
            "--github-job",
            "build",
            "--github-job",
            "ghost",
        ],
    );
    assert_eq!(outputs["hash_build"], own_hash(&repo, "build"));
    assert!(
        outputs["hash_ghost"].starts_with("unplanned-"),
        "{outputs:?}"
    );
    assert!(
        stdout.contains("::warning title=cigen plan::can't hash job `ghost`"),
        "{stdout}"
    );
}

#[test]
fn decide_writes_every_plan_and_says_why() {
    let repo = fixture();
    let (outputs, _, summary) = run(
        &repo,
        &[
            "plan",
            "--github-decide",
            "--github-job",
            "build",
            "--github-job",
            "test",
            "--github-job",
            "lint",
            "--hit",
            "build=true",
            "--hit",
            "test=false",
            "--hit",
            "lint=",
            "--needs",
            "test=build",
        ],
    );
    assert_eq!(outputs["plan_build"], "run", "test needs it and runs");
    assert_eq!(outputs["plan_test"], "run");
    assert_eq!(outputs["plan_lint"], "run", "its lookup failed");
    assert!(
        summary.contains("| `build` | run | passed before, but `test` needs it and runs |"),
        "{summary}"
    );
    assert!(
        summary.contains("| `lint` | run | no pass for this hash, or the lookup failed |"),
        "{summary}"
    );

    let (outputs, _, _) = run(
        &repo,
        &[
            "plan",
            "--github-decide",
            "--github-job",
            "build",
            "--hit",
            "build=true",
        ],
    );
    assert_eq!(outputs["plan_build"], "skip");
    let (outputs, _, _) = run(
        &repo,
        &[
            "plan",
            "--github-decide",
            "--github-job",
            "build",
            "--hit",
            "build=true",
            "--run-attempt",
            "2",
        ],
    );
    assert_eq!(outputs["plan_build"], "run", "re-run all");
}
