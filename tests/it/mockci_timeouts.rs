//! mockci's `timeout-minutes`, checked against what GitHub did with the same workflow
//! (https://github.com/DocSpring/cigen/actions/runs/47341295662; MOCK_CI.md lists the results).
//! GitHub timed out three things in one run; mockci interrupts one step per run, so each is a run
//! of its own here.

use crate::support;

use cigen_mockci::{Check, Event, Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

/// The experiment's workflow, with each `sleep 150` replaced by `true`: the timeout runs out as
/// the step starts.
const TIMEOUTS: &str = r#"on: push
jobs:
  job_timeout:
    runs-on: ubuntu-latest
    timeout-minutes: 1
    steps:
      - name: sleeping
        run: "true"
      - name: no_if
        run: echo no_if ran
      - name: if_always
        if: always()
        run: echo "always ran; job.status=${{ job.status }}"
      - name: if_cancelled
        if: cancelled()
        run: echo cancelled ran
      - name: if_failure
        if: failure()
        run: echo failure ran
  step_timeout:
    runs-on: ubuntu-latest
    steps:
      - name: sleeping
        id: sleeping
        timeout-minutes: 1
        run: "true"
      - name: no_if
        run: echo no_if ran
      - name: if_always
        if: always()
        run: echo "always ran; outcome=${{ steps.sleeping.outcome }}; job.status=${{ job.status }}"
      - name: if_cancelled
        if: cancelled()
        run: echo cancelled ran
      - name: if_failure
        if: failure()
        run: echo failure ran
  step_timeout_continue:
    runs-on: ubuntu-latest
    steps:
      - name: sleeping
        id: sleeping
        timeout-minutes: 1
        continue-on-error: true
        run: "true"
      - name: no_if
        run: echo "no_if ran; outcome=${{ steps.sleeping.outcome }}; conclusion=${{ steps.sleeping.conclusion }}"
  after_job_timeout_plain:
    needs: job_timeout
    runs-on: ubuntu-latest
    steps:
      - run: echo plain
  after_job_timeout_not_cancelled:
    needs: job_timeout
    if: ${{ !cancelled() }}
    runs-on: ubuntu-latest
    steps:
      - run: echo "not_cancelled; job_timeout=${{ needs.job_timeout.result }}"
  after_job_timeout_failure:
    needs: job_timeout
    if: failure()
    runs-on: ubuntu-latest
    steps:
      - run: echo "failure; job_timeout=${{ needs.job_timeout.result }}"
  after_job_timeout_always:
    needs: job_timeout
    if: always()
    runs-on: ubuntu-latest
    steps:
      - run: echo "always; job_timeout=${{ needs.job_timeout.result }}"
"#;

fn simulate(workflow: &str) -> (FixtureRepo, Simulator, Event) {
    let repo = FixtureRepo::new();
    repo.write(WORKFLOW, workflow);
    let sha = repo.commit("initial");
    let sim = Simulator::new(repo.path()).unwrap();
    let event = Event::Push {
        branch: "main".into(),
        sha,
    };
    (repo, sim, event)
}

fn steps(run: &RunReport, job: &str) -> Vec<(String, Outcome)> {
    run.job(job)
        .steps
        .iter()
        .map(|step| (step.name.clone(), step.conclusion))
        .collect()
}

fn step(name: &str, outcome: Outcome) -> (String, Outcome) {
    (name.to_string(), outcome)
}

#[test]
fn a_job_timeout_cancels_the_job_but_not_the_run() {
    let (_repo, mut sim, event) = simulate(TIMEOUTS);
    sim.time_out_during("job_timeout", "sleeping");
    let run = sim.run(WORKFLOW, &event).unwrap();
    assert_eq!(run.conclusion, Outcome::Failure, "{run}");

    let timed_out = run.job("job_timeout");
    assert_eq!(timed_out.result, Outcome::Cancelled, "{run}");
    assert_eq!(run.checks().get("job_timeout"), Check::Cancelled);
    assert_eq!(
        steps(&run, "job_timeout"),
        [
            step("sleeping", Outcome::Cancelled),
            step("no_if", Outcome::Skipped),
            step("if_always", Outcome::Success),
            step("if_cancelled", Outcome::Success),
            step("if_failure", Outcome::Skipped),
        ],
        "{run}"
    );
    assert!(
        timed_out
            .step("if_always")
            .log
            .contains("job.status=cancelled")
    );

    // The run isn't cancelled, so `!cancelled()` holds for the jobs after it, and a `cancelled`
    // need is neither a success nor a failure.
    for (job, result) in [
        ("after_job_timeout_plain", Outcome::Skipped),
        ("after_job_timeout_failure", Outcome::Skipped),
        ("after_job_timeout_not_cancelled", Outcome::Success),
        ("after_job_timeout_always", Outcome::Success),
    ] {
        assert_eq!(run.job(job).result, result, "{job}\n{run}");
    }
    assert!(
        run.job("after_job_timeout_always").steps[0]
            .log
            .contains("job_timeout=cancelled")
    );
}

#[test]
fn a_step_timeout_fails_the_step() {
    let (_repo, mut sim, event) = simulate(TIMEOUTS);
    sim.time_out_during("step_timeout", "sleeping");
    let run = sim.run(WORKFLOW, &event).unwrap();
    assert_eq!(run.conclusion, Outcome::Failure, "{run}");
    assert_eq!(run.job("step_timeout").result, Outcome::Failure, "{run}");
    assert_eq!(
        steps(&run, "step_timeout"),
        [
            step("sleeping", Outcome::Failure),
            step("no_if", Outcome::Skipped),
            step("if_always", Outcome::Success),
            step("if_cancelled", Outcome::Skipped),
            step("if_failure", Outcome::Success),
        ],
        "{run}"
    );
    let job = run.job("step_timeout");
    assert!(
        job.step("sleeping")
            .log
            .contains("The action 'sleeping' has timed out after 1 minutes.")
    );
    assert!(
        job.step("if_always")
            .log
            .contains("outcome=failure; job.status=failure"),
        "{run}"
    );
}

#[test]
fn a_step_timeout_with_continue_on_error_succeeds() {
    let (_repo, mut sim, event) = simulate(TIMEOUTS);
    sim.time_out_during("step_timeout_continue", "sleeping");
    let run = sim.run(WORKFLOW, &event).unwrap();
    assert_eq!(run.conclusion, Outcome::Success, "{run}");
    let job = run.job("step_timeout_continue");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert_eq!(job.check_conclusion(), Outcome::Success, "{run}");
    assert_eq!(job.step("sleeping").outcome, Outcome::Failure, "{run}");
    assert!(
        job.step("no_if")
            .log
            .contains("no_if ran; outcome=failure; conclusion=success"),
        "{run}"
    );
}

#[test]
fn only_a_timeout_minutes_can_run_out() {
    let (_repo, mut sim, event) = simulate(TIMEOUTS);
    sim.time_out_during("step_timeout", "no_if");
    let error = sim.run(WORKFLOW, &event).unwrap_err();
    assert!(
        format!("{error:#}").contains("neither it nor its job sets `timeout-minutes`"),
        "{error:#}"
    );
}

/// A job with job-level `continue-on-error` that times out, and a job that needs it.
const CONTINUE_ON_ERROR: &str = r#"on: push
jobs:
  allowed:
    runs-on: ubuntu-latest
    timeout-minutes: 1
    continue-on-error: true
    steps:
      - name: sleeping
        run: "true"
      - name: skipped
        if: ${{ false }}
        run: echo never
  after:
    needs: allowed
    runs-on: ubuntu-latest
    steps:
      - run: echo "allowed=${{ needs.allowed.result }}"
  dynamic:
    runs-on: ubuntu-latest
    timeout-minutes: ${{ fromJSON('5') }}
    steps:
      - name: sleeping
        run: "true"
"#;

/// GitHub tells the jobs that need it that a timed-out `continue-on-error` job succeeded, as it
/// does for one that fails, and they run.
#[test]
fn a_job_timeout_with_continue_on_error_reports_success() {
    let (_repo, mut sim, event) = simulate(CONTINUE_ON_ERROR);
    sim.time_out_during("allowed", "sleeping");
    let run = sim.run(WORKFLOW, &event).unwrap();
    let allowed = run.job("allowed");
    assert_eq!(allowed.result, Outcome::Success, "{run}");
    assert_eq!(allowed.step("sleeping").conclusion, Outcome::Cancelled);
    assert_eq!(allowed.check_conclusion(), Outcome::Cancelled, "{run}");
    assert!(
        run.job("after").steps[0].log.contains("allowed=success"),
        "{run}"
    );
    assert_eq!(run.conclusion, Outcome::Success, "{run}");
}

/// A step its `if` skips never starts, so it can't be stopped: the run fails instead of
/// pretending it was.
#[test]
fn a_skipped_step_cant_be_interrupted() {
    for cancel in [false, true] {
        let (_repo, mut sim, event) = simulate(CONTINUE_ON_ERROR);
        if cancel {
            sim.cancel_during("allowed", "skipped");
        } else {
            sim.time_out_during("allowed", "skipped");
        }
        let error = sim.run(WORKFLOW, &event).unwrap_err();
        assert!(
            format!("{error:#}").contains("which never ran"),
            "{error:#}"
        );
    }
}

#[test]
fn an_expression_timeout_cant_run_out() {
    let (_repo, mut sim, event) = simulate(CONTINUE_ON_ERROR);
    sim.time_out_during("dynamic", "sleeping");
    let error = sim.run(WORKFLOW, &event).unwrap_err();
    assert!(
        format!("{error:#}").contains("is an expression, which mockci doesn't evaluate"),
        "{error:#}"
    );
}
