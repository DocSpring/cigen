//! Order-only needs (`after:`) under the GitHub planner, end to end in mockci, in the shape that
//! asked for them: a frontend `build` that needs its `e2e` tests and runs after two unit-test
//! shards it consumes nothing from. A change that runs `build` no longer drags the shards along,
//! a change to a shard still reruns `build` (it's in build's hash), and the gate still fails on
//! any failure. The table at the end pins the generated condition: `build` runs only when each
//! `after` job succeeded or was planned to skip.

use crate::support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::planner::{change, green, run};
use support::skip::{push, simulator};

const JOBS: [&str; 5] = ["setup", "shard-1", "shard-2", "e2e", "build"];

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         setup:\n        inputs: ['setup/**']\n        steps:\n          \
         - run: { name: Set up, command: sh setup/setup.sh }\n      \
         shard:\n        needs: [setup]\n        matrix:\n          n: ['1', '2']\n        \
         inputs: ['tests/**']\n        steps:\n          \
         - run: { name: Unit tests, command: 'sh tests/shard.sh ${{ matrix.n }}' }\n      \
         e2e:\n        inputs: ['e2e/**']\n        steps:\n          \
         - run: { name: E2E, command: sh e2e/e2e.sh }\n      \
         build:\n        needs: [e2e]\n        after: [shard]\n        \
         inputs: ['frontend/**']\n        steps:\n          \
         - run: { name: Build, command: 'echo \"shards saw $(cat tests/value)\"' }\n",
    )
    .write("setup/setup.sh", "echo setting up\n")
    .write(
        "tests/shard.sh",
        "echo \"shard $1 tests $(cat tests/value)\"\n",
    )
    .write("tests/value", "one\n")
    .write("e2e/e2e.sh", "echo e2e\n")
    .write("frontend/app.js", "1\n")
    .generate();
    repo
}

/// The jobs that did their work; a job the plan skipped had no runner.
fn ran(run: &RunReport) -> Vec<&'static str> {
    JOBS.into_iter()
        .filter(|job| {
            let job = run.job(job);
            match job.result {
                Outcome::Skipped => {
                    assert!(job.steps.is_empty(), "a skipped job got a runner\n{run}");
                    false
                }
                _ => true,
            }
        })
        .collect()
}

fn started() -> (FixtureRepo, Simulator) {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &push(&repo.commit("initial")));
    green(&first);
    assert_eq!(ran(&first), JOBS, "{first}");
    (repo, sim)
}

#[test]
fn a_job_that_runs_no_longer_runs_the_jobs_in_its_after() {
    let (repo, mut sim) = started();
    // `build` hashes e2e's hash, so it runs, and needs e2e, which runs. The shards passed and
    // build consumes nothing from them: they skip.
    let sha = change(&repo, "e2e/e2e.sh", "echo e2e again\n");
    let report = run(&mut sim, &push(&sha));
    green(&report);
    assert_eq!(ran(&report), ["e2e", "build"], "{report}");
    let reason = report.job("cigen_plan").step("Plan the jobs").log.clone();
    assert!(
        reason.contains("is in `build`'s `after`: `build` consumes nothing from it"),
        "{report}"
    );

    let sha = change(&repo, "frontend/app.js", "2\n");
    let report = run(&mut sim, &push(&sha));
    green(&report);
    // e2e runs as well: `build` consumes from it.
    assert_eq!(ran(&report), ["e2e", "build"], "{report}");
}

#[test]
fn a_change_to_a_shard_still_reruns_the_build() {
    let (repo, mut sim) = started();
    let sha = change(&repo, "tests/value", "two\n");
    let report = run(&mut sim, &push(&sha));
    green(&report);
    // Every job runs: the shards their `setup`, and `build` its `e2e`.
    assert_eq!(ran(&report), JOBS, "{report}");
    assert!(
        report
            .job("build")
            .step("Build")
            .log
            .contains("shards saw two"),
        "{report}"
    );
}

#[test]
fn a_failing_shard_fails_the_gate_and_skips_the_build() {
    let (repo, mut sim) = started();
    repo.write("tests/value", "two\n");
    let sha = change(
        &repo,
        "tests/shard.sh",
        "[ \"$1\" = 2 ] && exit 1; echo ok\n",
    );
    let report = run(&mut sim, &push(&sha));
    assert_eq!(report.job("shard-2").result, Outcome::Failure, "{report}");
    assert_eq!(report.job("build").result, Outcome::Skipped, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
}

/// For each state of an `after` job, whether `build` runs: only on success or a planned skip.
#[test]
fn the_dependent_runs_only_when_its_after_jobs_succeeded_or_planned_to_skip() {
    // Success: a shard ran and passed (`a_change_to_a_shard_still_reruns_the_build`), and planned
    // skip (`a_job_that_runs_no_longer_runs_the_jobs_in_its_after`) run it; failure
    // (`a_failing_shard_fails_the_gate_and_skips_the_build`) doesn't. Here: the shards skipped by
    // GitHub because `setup`, which they need, failed; and a cancelled shard.
    let (repo, mut sim) = started();
    let sha = change(&repo, "setup/setup.sh", "exit 1\n");
    let report = run(&mut sim, &push(&sha));
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    assert_eq!(report.job("shard-1").result, Outcome::Skipped, "{report}");
    assert_eq!(report.job("build").result, Outcome::Skipped, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );

    let (repo, mut sim) = started();
    let sha = change(&repo, "tests/value", "three\n");
    sim.cancel_during("shard-1", "Unit tests");
    let report = sim
        .run(support::skip::WORKFLOW, &push(&sha))
        .expect("run the workflow");
    assert_ne!(report.job("shard-1").result, Outcome::Success, "{report}");
    assert_ne!(report.job("build").result, Outcome::Success, "{report}");
    assert!(report.job("build").steps.is_empty(), "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
}
