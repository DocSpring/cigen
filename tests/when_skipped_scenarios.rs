//! A job's stand-in (`when_skipped:`, #545) in mockci: it runs in the job's place exactly when
//! the job skips, with the job's environment, and the gate holds it to that. It never records a
//! pass and saves nothing.
//!
//! The workflow: `lint` hashes `src/`, and its stand-in runs `report.sh`, which is outside its
//! inputs, so changing it neither runs `lint` nor its stand-in on its own account.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::planner::{break_planner, change, green, run};
use support::skip::{push, simulator};

const STAND_IN: &str = "cigen_skipped_lint";

fn fixture(skip: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: {skip}\n    jobs:\n      \
             lint:\n        inputs: ['src/**']\n        env: {{ LINT_ENV: from-the-job }}\n        \
             when_skipped:\n          checkout: true\n          steps:\n            \
             - run: {{ name: Report, command: sh report.sh }}\n        steps:\n          \
             - run: {{ name: Lint, command: sh src/lint.sh }}\n"
        ),
    )
    .write("src/lint.sh", "echo lint\n")
    .write("report.sh", "echo \"reported $LINT_ENV\"\n")
    .generate();
    repo
}

fn started(skip: &str) -> (FixtureRepo, Simulator) {
    let repo = fixture(skip);
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &push(&repo.commit("initial")));
    assert_eq!(first.job("lint").result, Outcome::Success, "{first}");
    (repo, sim)
}

fn step_names(run: &RunReport, job: &str) -> Vec<String> {
    run.job(job)
        .steps
        .iter()
        .map(|step| step.name.clone())
        .collect()
}

/// The gate failed, and its check's log says `text`.
fn gate_failed_with(run: &RunReport, text: &str) {
    let gate = run.job("cigen_gate");
    assert_eq!(gate.result, Outcome::Failure, "{run}");
    let log = &gate.step("Check the jobs' results").log;
    assert!(
        log.contains(text),
        "`{text}` isn't in the check's log\n{run}"
    );
}

#[test]
fn the_stand_in_skips_when_the_job_runs() {
    let (repo, mut sim) = started("planner");
    let report = run(
        &mut sim,
        &push(&change(&repo, "src/lint.sh", "echo lint 2\n")),
    );
    green(&report);
    assert_eq!(report.job("lint").result, Outcome::Success, "{report}");
    assert_eq!(report.job(STAND_IN).result, Outcome::Skipped, "{report}");
}

/// It runs with the job's environment and a checkout, and only its own steps: nothing records a
/// pass or touches the cache.
#[test]
fn the_stand_in_runs_in_the_jobs_place_when_the_plan_skips_it() {
    let (repo, mut sim) = started("planner");
    let report = run(&mut sim, &push(&change(&repo, "README.md", "unrelated\n")));
    green(&report);
    assert_eq!(report.job("lint").result, Outcome::Skipped, "{report}");
    let stand_in = report.job(STAND_IN);
    assert_eq!(stand_in.result, Outcome::Success, "{report}");
    assert!(
        stand_in
            .step("Report")
            .log
            .contains("reported from-the-job"),
        "{report}"
    );
    assert_eq!(
        step_names(&report, STAND_IN),
        ["Checkout repository", "Report"],
        "{report}"
    );
    assert!(stand_in.cache_events.is_empty(), "{report}");
    assert!(
        step_names(&report, "cigen_gate")
            .iter()
            .all(|name| !name.contains(STAND_IN)),
        "the gate records nothing for the stand-in\n{report}"
    );

    // Its own pass recorded nothing: the job still skips on the next commit, and a change to its
    // inputs runs it.
    let next = run(&mut sim, &push(&change(&repo, "README.md", "again\n")));
    assert_eq!(next.job("lint").result, Outcome::Skipped, "{next}");
    let changed = run(&mut sim, &push(&change(&repo, "src/lint.sh", "echo 3\n")));
    assert_eq!(changed.job("lint").result, Outcome::Success, "{changed}");
    assert_eq!(changed.job(STAND_IN).result, Outcome::Skipped, "{changed}");
}

#[test]
fn a_failed_stand_in_fails_the_gate() {
    let (repo, mut sim) = started("planner");
    let report = run(&mut sim, &push(&change(&repo, "report.sh", "exit 1\n")));
    assert_eq!(report.job("lint").result, Outcome::Skipped, "{report}");
    assert_eq!(report.job(STAND_IN).result, Outcome::Failure, "{report}");
    gate_failed_with(&report, &format!("`{STAND_IN}` failed"));
}

/// A stand-in that skipped though the plan skipped its job reported nothing in its place.
#[test]
fn a_stand_in_that_skips_with_its_job_fails_the_gate() {
    let (repo, mut sim) = started("planner");
    let sha = break_planner(
        &repo,
        "if: ${{ needs.cigen_plan.outputs.plan_lint == 'skip' }}",
        "if: ${{ false }}",
    );
    let report = run(&mut sim, &push(&sha));
    assert_eq!(report.job("lint").result, Outcome::Skipped, "{report}");
    assert_eq!(report.job(STAND_IN).result, Outcome::Skipped, "{report}");
    gate_failed_with(&report, "it stands in for a job the plan skipped");
}

/// A job that checks its own pass runs the stand-in's steps itself, after its skip step.
#[test]
fn a_job_that_checks_its_own_pass_runs_the_steps_when_it_skips() {
    let (repo, mut sim) = started("in_job");
    let first = run(&mut sim, &push(&change(&repo, "src/lint.sh", "echo 2\n")));
    let lint = first.job("lint");
    assert_eq!(lint.step("Lint").outcome, Outcome::Success, "{first}");
    assert_eq!(lint.step("Report").outcome, Outcome::Skipped, "{first}");

    let skipped = run(&mut sim, &push(&change(&repo, "README.md", "unrelated\n")));
    let lint = skipped.job("lint");
    assert_eq!(lint.step("Lint").outcome, Outcome::Skipped, "{skipped}");
    assert_eq!(lint.step("Report").outcome, Outcome::Success, "{skipped}");
    assert!(
        lint.step("Report").log.contains("reported from-the-job"),
        "{skipped}"
    );
}
