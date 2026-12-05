//! mockci's background steps and step groups, as GitHub documents them: a background step's
//! result (its failure, outputs and environment) reaches the job only at a `wait` or `wait-all`
//! that includes it, or at the implicit `wait-all` before the post steps; `parallel:` runs its
//! steps as background steps and waits for them; `cancel:` drops a background step's result.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

fn run(steps: &str) -> RunReport {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        &format!("on: push\njobs:\n  job:\n    runs-on: ubuntu-latest\n    steps:\n{steps}"),
    );
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.run(
        WORKFLOW,
        &Event::Push {
            branch: "main".into(),
            sha,
        },
    )
    .unwrap()
}

fn steps(run: &RunReport) -> Vec<(String, Outcome)> {
    run.job("job")
        .steps
        .iter()
        .map(|step| (step.name.clone(), step.conclusion))
        .collect()
}

fn step(name: &str, outcome: Outcome) -> (String, Outcome) {
    (name.to_string(), outcome)
}

const FAILING_IN_BACKGROUND: &str = "      - name: server
        id: server
        run: exit 1
        background: true
      - name: tests
        run: echo \"status=${{ job.status }}\"
";

#[test]
fn a_background_failure_fails_the_job_at_the_wait_not_before() {
    let run = run(&format!(
        "{FAILING_IN_BACKGROUND}      - name: waiting
        wait-all:
      - name: after
        run: echo after
"
    ));
    assert_eq!(run.job("job").result, Outcome::Failure, "{run}");
    assert_eq!(
        steps(&run),
        [
            step("server", Outcome::Failure),
            step("tests", Outcome::Success),
            step("waiting", Outcome::Failure),
            step("after", Outcome::Skipped),
        ],
        "{run}"
    );
    // Before the wait, the job hadn't failed.
    assert!(
        run.job("job").step("tests").log.contains("status=success"),
        "{run}"
    );
}

#[test]
fn a_background_failure_with_no_wait_fails_the_job_at_the_end() {
    let run = run(FAILING_IN_BACKGROUND);
    assert_eq!(run.job("job").result, Outcome::Failure, "{run}");
    assert_eq!(
        steps(&run),
        [
            step("server", Outcome::Failure),
            step("tests", Outcome::Success)
        ]
    );
}

#[test]
fn a_background_steps_outputs_arrive_at_its_wait() {
    let run = run("      - id: make
        run: echo \"value=made\" >> \"$GITHUB_OUTPUT\"
        background: true
      - name: before
        run: echo \"before=[${{ steps.make.outputs.value }}]\"
      - wait: make
      - name: later
        run: echo \"later=[${{ steps.make.outputs.value }}]\"
");
    assert_eq!(run.job("job").result, Outcome::Success, "{run}");
    let job = run.job("job");
    assert!(job.step("before").log.contains("before=[]"), "{run}");
    assert!(job.step("later").log.contains("later=[made]"), "{run}");
}

#[test]
fn continue_on_error_keeps_a_background_failure_from_failing_the_wait() {
    let run = run("      - id: flaky
        run: exit 1
        background: true
        continue-on-error: true
      - wait: [flaky]
");
    assert_eq!(run.job("job").result, Outcome::Success, "{run}");
}

#[test]
fn a_cancelled_background_step_fails_nothing() {
    let run = run("      - name: monitor
        id: monitor
        run: exit 1
        background: true
      - cancel: monitor
");
    assert_eq!(run.job("job").result, Outcome::Success, "{run}");
    assert_eq!(
        run.job("job").step("monitor").conclusion,
        Outcome::Cancelled
    );
}

#[test]
fn a_parallel_group_waits_for_its_steps_and_fails_with_them() {
    let run = run("      - parallel:
          - name: one
            run: echo one
          - name: two
            run: exit 1
      - name: after
        run: echo after
");
    assert_eq!(run.job("job").result, Outcome::Failure, "{run}");
    assert_eq!(
        steps(&run),
        [
            step("one", Outcome::Success),
            step("two", Outcome::Failure),
            step("Run 2 steps in parallel", Outcome::Failure),
            step("after", Outcome::Skipped),
        ],
        "{run}"
    );
}

#[test]
fn background_from_an_expression_is_evaluated_when_the_step_starts() {
    let run = run("      - name: server
        run: exit 1
        background: ${{ github.event_name == 'push' }}
      - name: tests
        run: echo tests
");
    // In the background, its failure lets `tests` run, and fails the job only at the end.
    assert_eq!(run.job("job").result, Outcome::Failure, "{run}");
    assert_eq!(run.job("job").step("tests").conclusion, Outcome::Success);
}

fn refused(steps: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        &format!("on: push\njobs:\n  job:\n    runs-on: ubuntu-latest\n    steps:\n{steps}"),
    );
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let error = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha,
            },
        )
        .expect_err("refused");
    format!("{error:#}")
}

#[test]
fn what_github_refuses_is_refused() {
    let error = refused("      - wait-all:\n        if: always()\n");
    assert!(error.contains("can't have `if:`"), "{error}");
    let error = refused("      - wait: nothing\n");
    assert!(error.contains("names no background step"), "{error}");
    let error =
        refused("      - parallel:\n          - parallel:\n              - run: echo nested\n");
    assert!(error.contains("can't be inside one"), "{error}");
    let error = refused("      - run: echo hi\n        background: sometimes\n");
    assert!(error.contains("`background` must be"), "{error}");
}
