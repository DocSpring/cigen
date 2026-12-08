//! A planned GitHub matrix job that uses an action by tag (no modules): the plan resolves the
//! tag to a commit, and each entry's hash covers that commit. An entry records its own pass only
//! after checking that the runner ran that commit (`cigen check-toolchains`), as a job with
//! modules does. Otherwise it saves a pass under a commit it didn't run: the gate refuses the
//! unit (`cigen_unchecked`), but the next run plans the matrix, every entry skips its tests on
//! that pass, and the gate records the unit, with the plan's commit never tested (the review of
//! #393, round 2). The non-matrix twins are in `tests/action_refs.rs`.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::skip::push;

const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";

/// A planned matrix job (no modules) that uses `acme/setup-thing@v1`, checking its refs again
/// against `job_refs`.
fn matrix_with_action(job_refs: &Path) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      test:\n        \
             image: ubuntu-latest\n        inputs: ['src/**']\n        env:\n          \
             CIGEN_ACTION_REFS_FILE: file://{}\n        github:\n          strategy:\n            \
             fail-fast: false\n            matrix:\n              shard: [a, b]\n        steps:\n          \
             - uses: acme/setup-thing@v1\n          - run: {{ name: Run tests, command: echo ok }}\n",
            job_refs.display()
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    repo
}

fn point(refs: &Path, commit: Option<&str>) {
    let json = match commit {
        Some(commit) => format!(r#"{{"acme/setup-thing@v1": "{commit}"}}"#),
        None => "{}".to_string(),
    };
    std::fs::write(refs, json).unwrap();
}

fn simulator(repo: &FixtureRepo, refs: &Path) -> Simulator {
    let mut sim = support::skip::simulator(repo);
    sim.runner_env(
        "CIGEN_ACTION_REFS_FILE",
        &format!("file://{}", refs.display()),
    )
    .stub_action("acme/setup-thing", []);
    sim
}

fn entries_ran(run: &RunReport) -> Vec<bool> {
    let job = run.job("test");
    if job.result == Outcome::Skipped {
        return vec![false, false];
    }
    ["a", "b"]
        .iter()
        .map(|s| job.entry(&format!("test ({s})")).ran("Run tests"))
        .collect()
}

/// The non-matrix twin is tests/action_refs.rs `a_tag_that_moves_after_the_plan_records_no_pass`:
/// the job ran B under A's hash, so it records nothing, and the next run on A must run the tests.
#[test]
fn a_tag_that_moves_after_the_plan_records_no_entry_pass() {
    let dir = tempfile::tempdir().unwrap();
    let (plan, job) = (dir.path().join("plan.json"), dir.path().join("job.json"));
    point(&plan, Some(A));
    point(&job, Some(B));
    let repo = matrix_with_action(&job);
    let mut sim = simulator(&repo, &plan);
    let sha = repo.commit("initial");
    let mut run = || support::planner::run(&mut sim, &push(&sha));

    let first = run();
    support::planner::green(&first);
    assert_eq!(entries_ran(&first), [true, true], "{first}");
    assert!(!first.job("cigen_gate").ran("Record test"), "{first}");
    point(&job, Some(A));
    let second = run();
    support::planner::green(&second);
    assert_eq!(
        entries_ran(&second),
        [true, true],
        "FALSE SKIP: no pass was recorded under A, yet the entries skipped their tests\n{second}"
    );
}

/// Non-matrix twin: `a_planned_job_that_cant_check_its_refs_records_no_pass` runs the tests on
/// every attempt.
#[test]
fn an_entry_that_cant_check_its_refs_records_no_pass() {
    let dir = tempfile::tempdir().unwrap();
    let (plan, job) = (dir.path().join("plan.json"), dir.path().join("job.json"));
    point(&plan, Some(A));
    point(&job, None);
    let repo = matrix_with_action(&job);
    let mut sim = simulator(&repo, &plan);
    let sha = repo.commit("initial");
    let mut run = || support::planner::run(&mut sim, &push(&sha));
    for attempt in 0..2 {
        let run = run();
        support::planner::green(&run);
        assert_eq!(
            entries_ran(&run),
            [true, true],
            "attempt {attempt}: FALSE SKIP of an entry that never checked its refs\n{run}"
        );
    }
}
