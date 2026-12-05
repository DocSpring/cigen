//! `cancel:` in mockci, and a cancelled run, for background steps. GitHub stops a cancelled
//! background step with `SIGTERM`, then `SIGKILL` after a short grace period; mockci runs its
//! work then, within that grace period.

mod support;

use cigen_mockci::Outcome;
use support::background::{run, run_with, step, steps};

/// A step that failed before the cancel stays failed: cancelling it changes nothing.
#[test]
fn cancelling_a_step_already_waited_for_keeps_its_failure() {
    let run = run("      - name: flaky
        id: flaky
        run: exit 1
        background: true
      - wait: flaky
        continue-on-error: true
      - cancel: flaky
");
    assert_eq!(
        run.job("job").step("flaky").conclusion,
        Outcome::Failure,
        "{run}"
    );
}

/// A background step still running when it's cancelled is killed after a short grace period,
/// and fails nothing.
#[test]
fn a_cancelled_background_step_still_running_fails_nothing() {
    let started = std::time::Instant::now();
    let run = run("      - name: monitor
        id: monitor
        run: sleep 60
        background: true
      - cancel: monitor
");
    assert_eq!(run.job("job").result, Outcome::Success, "{run}");
    assert_eq!(
        run.job("job").step("monitor").conclusion,
        Outcome::Cancelled,
        "{run}"
    );
    assert!(started.elapsed().as_secs() < 30, "the step wasn't killed");
}

/// A background step that failed before its cancel stays failed, and fails the cancel step.
#[test]
fn a_background_step_that_failed_before_its_cancel_fails_the_job() {
    let run = run("      - name: flaky
        id: flaky
        run: exit 1
        background: true
      - name: later
        run: sleep 1
      - name: stop
        cancel: flaky
");
    assert_eq!(run.job("job").result, Outcome::Failure, "{run}");
    assert_eq!(
        steps(&run),
        [
            step("flaky", Outcome::Failure),
            step("later", Outcome::Success),
            step("stop", Outcome::Failure),
        ],
        "{run}"
    );
}

/// One that finished before its cancel keeps what it did.
#[test]
fn a_background_step_that_finished_before_its_cancel_keeps_its_files() {
    let run = run("      - id: build
        run: echo built > artifact.txt
        background: true
      - cancel: build
      - name: after
        run: cat artifact.txt
");
    assert_eq!(run.job("job").result, Outcome::Success, "{run}");
    assert!(run.job("job").step("after").log.contains("built"), "{run}");
}

/// When the run is cancelled, its background steps stop with it: their work never runs.
#[test]
fn a_cancelled_run_cancels_its_background_steps() {
    let run = run_with(
        "      - name: flaky
        id: flaky
        run: exit 1
        background: true
      - name: slow
        run: sleep 1
",
        |sim| {
            sim.cancel_during("job", "slow");
        },
    );
    assert_eq!(run.job("job").result, Outcome::Cancelled, "{run}");
    assert_eq!(
        run.job("job").step("flaky").conclusion,
        Outcome::Cancelled,
        "{run}"
    );
}

/// A step that failed while the steps after it ran, before its cancel, fails: its work gets the
/// time it has been running since it started, then the grace period.
#[test]
fn a_background_step_that_failed_while_later_steps_ran_fails_at_its_cancel() {
    let run = run("      - name: lint
        id: lint
        run: sleep 5; echo lint failed; exit 1
        background: true
      - name: long
        run: sleep 8
      - name: stop
        cancel: lint
");
    assert_eq!(run.job("job").result, Outcome::Failure, "{run}");
    assert_eq!(
        run.job("job").step("lint").conclusion,
        Outcome::Failure,
        "{run}"
    );
    assert_eq!(
        run.job("job").step("stop").conclusion,
        Outcome::Failure,
        "{run}"
    );
}
