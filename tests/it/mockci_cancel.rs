//! mockci's cancelled runs, checked against what GitHub did with the same workflow
//! (https://github.com/DocSpring/cigen/actions/runs/47341295798, cancelled while `slow` slept;
//! MOCK_CI.md lists the results). Also the implicit `success()` over a job's whole dependency
//! chain, and what a failed job with job-level `continue-on-error` reports.

use crate::support;

use cigen_mockci::{Check, Event, Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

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

/// The experiment's workflow, with `sleep 300` replaced by `true`: the cancel arrives as the step
/// starts.
const CANCEL: &str = r#"on: push
jobs:
  slow:
    runs-on: ubuntu-latest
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
      - name: if_not_cancelled
        if: ${{ !cancelled() }}
        run: echo not_cancelled ran
      - name: if_failure
        if: failure()
        run: echo failure ran
  quick:
    runs-on: ubuntu-latest
    steps:
      - run: echo quick
  after_plain:
    needs: slow
    runs-on: ubuntu-latest
    steps:
      - run: echo after_plain
  after_always:
    needs: slow
    if: always()
    runs-on: ubuntu-latest
    steps:
      - run: echo "after_always; slow=${{ needs.slow.result }}"
  after_not_cancelled:
    needs: slow
    if: ${{ !cancelled() }}
    runs-on: ubuntu-latest
    steps:
      - run: echo after_not_cancelled
  after_failure:
    needs: slow
    if: failure()
    runs-on: ubuntu-latest
    steps:
      - run: echo after_failure
  after_cancelled:
    needs: slow
    if: cancelled()
    runs-on: ubuntu-latest
    steps:
      - run: echo "after_cancelled; slow=${{ needs.slow.result }}"
  chain_always:
    needs: after_plain
    if: always()
    runs-on: ubuntu-latest
    steps:
      - run: echo "chain_always; after_plain=${{ needs.after_plain.result }}"
  gate:
    needs: [slow, quick, after_plain, after_not_cancelled]
    if: always()
    runs-on: ubuntu-latest
    steps:
      - run: echo "slow=${{ needs.slow.result }} after_plain=${{ needs.after_plain.result }}"
      - name: gate_sees_cancelled
        if: cancelled()
        run: echo "cancelled() is true in the gate"
"#;

fn steps(run: &RunReport, job: &str) -> Vec<(String, Outcome)> {
    run.job(job)
        .steps
        .iter()
        .map(|step| (step.name.clone(), step.conclusion))
        .collect()
}

#[test]
fn a_cancelled_run_matches_what_github_did() {
    let (_repo, mut sim, event) = simulate(CANCEL);
    sim.cancel_during("slow", "sleeping");
    let run = sim.run(WORKFLOW, &event).unwrap();
    assert_eq!(run.conclusion, Outcome::Cancelled, "{run}");

    let results =
        |jobs: &[&str]| -> Vec<Outcome> { jobs.iter().map(|job| run.job(job).result).collect() };
    // As on GitHub: the running job is cancelled, and so is every queued job whose `if` is false
    // once `cancelled()` is true. Jobs with `always()` or `cancelled()` run.
    assert_eq!(
        results(&[
            "slow",
            "after_plain",
            "after_failure",
            "after_not_cancelled"
        ]),
        [Outcome::Cancelled; 4],
        "{run}"
    );
    assert_eq!(
        results(&[
            "quick",
            "after_always",
            "after_cancelled",
            "chain_always",
            "gate"
        ]),
        [Outcome::Success; 5],
        "{run}"
    );
    for job in ["after_plain", "after_failure", "after_not_cancelled"] {
        assert!(run.job(job).steps.is_empty(), "{run}");
    }

    let step = |name: &str, outcome| (name.to_string(), outcome);
    assert_eq!(
        steps(&run, "slow"),
        [
            step("sleeping", Outcome::Cancelled),
            step("no_if", Outcome::Skipped),
            step("if_always", Outcome::Success),
            step("if_cancelled", Outcome::Success),
            step("if_not_cancelled", Outcome::Skipped),
            step("if_failure", Outcome::Skipped),
        ],
        "{run}"
    );
    assert!(
        run.job("slow").steps[2]
            .log
            .contains("job.status=cancelled"),
        "{run}"
    );
    // A job that starts after the cancel sees `cancelled()` false in its steps, as on GitHub.
    let gate = run.job("gate");
    assert!(
        gate.steps[0]
            .log
            .contains("slow=cancelled after_plain=cancelled")
    );
    assert_eq!(gate.steps[1].conclusion, Outcome::Skipped, "{run}");

    let checks = run.checks();
    assert_eq!(checks.get("slow"), Check::Cancelled);
    assert_eq!(checks.get("after_plain"), Check::Cancelled);
    assert!(!checks.satisfies(&["after_plain"]));
}

#[test]
fn a_cancel_at_a_step_that_never_runs_is_an_error() {
    let (_repo, mut sim, event) = simulate(CANCEL);
    sim.cancel_during("slow", "no such step");
    let error = sim.run(WORKFLOW, &event).unwrap_err();
    assert!(format!("{error:#}").contains("never ran"), "{error:#}");
}

#[test]
fn rerun_failed_refuses_a_run_with_cancelled_jobs() {
    let (_repo, mut sim, event) = simulate(CANCEL);
    sim.cancel_during("slow", "sleeping");
    let run = sim.run(WORKFLOW, &event).unwrap();
    let error = sim.rerun_failed(&run).unwrap_err();
    assert!(format!("{error:#}").contains("cancelled"), "{error:#}");
}

/// "A failure or skip applies to all jobs in the dependency chain from the point of failure or
/// skip onwards": `report` succeeds under `always()` after `build` failed, and `deploy`, which
/// needs only `report`, still doesn't run without a status function of its own.
#[test]
fn the_implicit_success_covers_the_whole_dependency_chain() {
    let workflow = r#"on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: exit 1
  report:
    needs: build
    if: always()
    runs-on: ubuntu-latest
    steps:
      - run: echo report
  deploy:
    needs: report
    runs-on: ubuntu-latest
    steps:
      - run: echo deploy
  notify_failure:
    needs: report
    if: failure()
    runs-on: ubuntu-latest
    steps:
      - run: echo notify
"#;
    let (_repo, mut sim, event) = simulate(workflow);
    let run = sim.run(WORKFLOW, &event).unwrap();
    assert_eq!(run.job("report").result, Outcome::Success, "{run}");
    assert_eq!(run.job("deploy").result, Outcome::Skipped, "{run}");
    assert_eq!(
        run.job("notify_failure").result,
        Outcome::Success,
        "`failure()` is true when any ancestor failed\n{run}"
    );
}

/// As on GitHub (https://github.com/DocSpring/cigen/actions/runs/47341914933): the job's check
/// run fails, but its dependents see `success`, `failure()` is false for them, and the run
/// succeeds. A final `if: success()` step is the way to tell from outside that the job passed.
#[test]
fn a_failed_continue_on_error_job_looks_successful_to_its_dependents() {
    let workflow = r#"on: push
jobs:
  coe:
    runs-on: ubuntu-latest
    continue-on-error: true
    outputs:
      passed: ${{ steps.passed.outputs.passed }}
    steps:
      - run: exit 1
      - id: passed
        if: success()
        run: echo "passed=true" >> "$GITHUB_OUTPUT"
  after_plain:
    needs: coe
    runs-on: ubuntu-latest
    steps:
      - run: echo "coe=${{ needs.coe.result }} passed=${{ needs.coe.outputs.passed }}"
  after_failure:
    needs: coe
    if: failure()
    runs-on: ubuntu-latest
    steps:
      - run: echo after_failure
"#;
    let (_repo, mut sim, event) = simulate(workflow);
    let run = sim.run(WORKFLOW, &event).unwrap();
    assert_eq!(run.conclusion, Outcome::Success, "{run}");
    let coe = run.job("coe");
    assert_eq!(coe.result, Outcome::Success, "{run}");
    assert_eq!(coe.check_conclusion(), Outcome::Failure, "{run}");
    assert_eq!(run.checks().get("coe"), Check::Failure);
    assert_eq!(coe.steps[1].conclusion, Outcome::Skipped, "{run}");
    assert_eq!(
        run.job("after_plain").steps[0].log.trim_end(),
        "coe=success passed=",
        "{run}"
    );
    assert_eq!(run.job("after_failure").result, Outcome::Skipped, "{run}");
}

/// GitHub rejects the whole workflow file for a status function outside `if:` ("Unrecognized
/// function: 'cancelled'"), even in a step that would never run.
#[test]
fn a_status_function_outside_if_rejects_the_workflow() {
    let workflow = r#"on: push
jobs:
  gate:
    runs-on: ubuntu-latest
    steps:
      - run: echo fine
      - if: failure()
        run: echo "cancelled=${{ cancelled() }}"
"#;
    let (_repo, mut sim, event) = simulate(workflow);
    let error = sim.run(WORKFLOW, &event).unwrap_err();
    assert!(format!("{error:#}").contains("only in `if:`"), "{error:#}");
}
