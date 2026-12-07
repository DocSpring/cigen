//! A job whose own `if` decides for itself (`!cancelled()`, `always()`, `failure()`) and that
//! checks its own pass in the job can succeed when a job it needs failed. It then passed on a
//! broken job's output, so it records nothing, and the next run with the same inputs does its
//! work again: a `failure()` job that recorded would skip its steps the next time the same
//! failure came.

use crate::support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, WORKFLOW, push, simulator};

/// `build` fails when `src/check.sh` does; `after` needs it and runs under `after_if`.
fn repo(skip: &str, after_if: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      \
             build:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
             - run: {{ name: Check, command: sh src/check.sh }}\n      \
             after:\n        image: rust:latest\n        needs: [build]\n        \
             inputs: ['after/**']\n        github:\n          if: {after_if}\n        steps:\n          \
             - run: {{ name: After, command: sh after/after.sh }}\n"
        ),
    )
    .write("src/check.sh", "echo broken; exit 1\n")
    .write("after/after.sh", "echo after\n")
    .generate();
    repo
}

/// Whether `after` did its work (rather than skipping its steps on a pass).
fn after_worked(run: &RunReport) -> bool {
    let after = run.job("after");
    assert_eq!(after.result, Outcome::Success, "{run}");
    after.ran("After") && !after.ran(SKIP_STEP)
}

#[test]
fn a_job_that_succeeds_after_a_failed_need_records_nothing() {
    for (skip, after_if) in [
        ("", "'!cancelled()'"),
        ("", "always()"),
        ("", "failure()"),
        // Under the planner, a `failure()` job is left out and checks its own pass in the job.
        ("    skip: planner\n", "failure()"),
    ] {
        let repo = repo(skip, after_if);
        let mut sim = simulator(&repo);
        let sha = repo.commit("a failing build");
        for attempt in 1..=2 {
            let run = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
            assert_eq!(run.job("build").result, Outcome::Failure, "{run}");
            assert!(after_worked(&run), "{skip}{after_if}, run {attempt}: {run}");
        }
    }
}

/// When every need succeeded, the job records and skips as before.
#[test]
fn a_job_whose_needs_succeeded_still_records() {
    let repo = repo("", "'!cancelled()'");
    repo.write("src/check.sh", "echo fine\n");
    let mut sim = simulator(&repo);
    let sha = repo.commit("a passing build");
    let first = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(after_worked(&first), "{first}");
    let again = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(!after_worked(&again), "{again}");
}

/// `a` fails; `b` (`always()`) needs it and succeeds; `after` (`!cancelled()`) needs only `b`.
/// In the job, `after` sees only that `b` succeeded, not that `a` failed behind it, so a job
/// whose own `if` decides for itself records nothing when another such job is among the jobs it
/// waits for: the next run, with `a` still failing, does its work again.
#[test]
fn a_job_behind_another_that_decides_itself_records_nothing() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      \
         a:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
         - run: { name: Check, command: sh src/check.sh }\n      \
         b:\n        image: rust:latest\n        needs: [a]\n        inputs: ['b/**']\n        \
         github:\n          if: always()\n        steps:\n          - run: { name: B, command: echo b }\n      \
         after:\n        image: rust:latest\n        needs: [b]\n        inputs: ['after/**']\n        \
         github:\n          if: '!cancelled()'\n        steps:\n          \
         - run: { name: After, command: sh after/after.sh }\n",
    )
    .write("src/check.sh", "echo broken; exit 1\n")
    .write("b/x", "x\n")
    .write("after/after.sh", "echo after\n")
    .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("a failing a");
    for attempt in 1..=2 {
        let run = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
        assert_eq!(run.job("a").result, Outcome::Failure, "{run}");
        assert!(after_worked(&run), "run {attempt}: {run}");
    }
}
