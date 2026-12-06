//! An action from another repository (`uses: acme/setup-thing@v1`) is hashed by the commit its
//! tag or branch points to (known problem 39), so moving the tag reruns the job. The servers are
//! stood in for by a `file://` JSON of ref → commit (`CIGEN_ACTION_REFS_FILE`).

mod support;

use cigen_mockci::{RunReport, Simulator};
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, tests_ran};

const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";
const PLANNER: &str = "    skip: planner\n";

/// A test job that uses `acme/setup-thing@v1`; `workflow` is the workflow's own keys, `extra`
/// more of the job's.
fn project(workflow: &str, extra: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n{workflow}    jobs:\n      test:\n        \
             image: ubuntu-latest\n        inputs: ['src/**']\n{extra}        steps:\n          \
             - uses: acme/setup-thing@v1\n          - run: {{ name: Run tests, command: echo \
             ok }}\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    repo
}

/// Points `acme/setup-thing@v1` at `commit`, or, with `None`, at nothing.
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

fn log(run: &RunReport) -> String {
    run.job("test")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect()
}

#[test]
fn moving_the_tag_to_new_code_reruns_the_job() {
    let repo = project("", "");
    let dir = tempfile::tempdir().unwrap();
    let refs = dir.path().join("refs.json");
    point(&refs, Some(A));
    let mut sim = simulator(&repo, &refs);
    let sha = repo.commit("initial");
    let mut run = || sim.run(WORKFLOW, &push(&sha)).unwrap();

    assert!(tests_ran(&run()), "first run");
    assert!(!tests_ran(&run()), "v1 still at A: skip");
    point(&refs, Some(B));
    assert!(tests_ran(&run()), "v1 moved to B: the job must run");
    assert!(!tests_ran(&run()), "v1 still at B: skip");
    point(&refs, Some(A));
    assert!(!tests_ran(&run()), "v1 back at A, which passed: skip");
}

#[test]
fn a_ref_that_cant_be_resolved_runs_the_job_every_time() {
    let repo = project("", "");
    let dir = tempfile::tempdir().unwrap();
    let refs = dir.path().join("refs.json");
    point(&refs, None);
    let mut sim = simulator(&repo, &refs);
    let sha = repo.commit("initial");

    for attempt in 0..2 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(
            tests_ran(&run),
            "attempt {attempt}: the job must run\n{run}"
        );
        assert!(
            log(&run).contains("action `acme/setup-thing@v1`, which couldn't be resolved"),
            "attempt {attempt}: no warning\n{run}"
        );
    }
}

#[test]
fn a_planned_job_hashes_its_plans_commit() {
    // The job's own environment points it at a stand-in with no refs, so a job that resolved
    // `v1` itself would hash a value used once and never skip.
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty.json");
    point(&empty, None);
    let repo = project(
        PLANNER,
        &format!(
            "        env:\n          CIGEN_ACTION_REFS_FILE: file://{}\n",
            empty.display()
        ),
    );
    let refs = dir.path().join("refs.json");
    point(&refs, Some(A));
    let mut sim = simulator(&repo, &refs);
    let sha = repo.commit("initial");
    let mut run = || support::planner::run(&mut sim, &push(&sha));

    let first = run();
    support::planner::green(&first);
    assert!(first.job("test").ran("Run tests"), "{first}");
    assert!(
        !log(&first).contains("couldn't be resolved"),
        "the job must not resolve the ref itself\n{first}"
    );
    let second = run();
    support::planner::green(&second);
    assert!(
        second.job("test").steps.is_empty(),
        "the plan's commit passed: the plan skips the job\n{second}"
    );
    point(&refs, Some(B));
    let third = run();
    support::planner::green(&third);
    assert!(
        third.job("test").ran("Run tests"),
        "v1 moved to B: the job must run\n{third}"
    );
}
