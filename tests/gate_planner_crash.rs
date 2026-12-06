//! The planner failing never fails `cigen_gate`. GitHub's `failure()` and `success()` read every
//! job a job depends on, directly or not, the planner included: when it crashes, a job after a
//! planned one whose `if` GitHub reads as written (`!failure()`, `!cancelled() && success()`)
//! skips, and the planner's own result explains that skip.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::planner::{break_planner, green, run};
use support::skip::{push, simulator};

/// `lint` is planned; `jobs` follow it.
fn crashed(jobs: &str) -> RunReport {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             lint:\n        inputs: ['src/**']\n        steps:\n          \
             - run: {{ name: Lint, command: sh src/lint.sh }}\n{jobs}"
        ),
    )
    .write("src/lint.sh", "echo lint\n")
    .generate();
    let mut sim: Simulator = simulator(&repo);
    green(&run(&mut sim, &push(&repo.commit("initial"))));
    let sha = break_planner(
        &repo,
        "        cigen plan --github-hashes",
        "        exit 3\n        cigen plan --github-hashes",
    );
    let run = run(&mut sim, &push(&sha));
    assert_eq!(run.job("cigen_plan").result, Outcome::Failure, "{run}");
    run
}

fn after_lint(name: &str, condition: Option<&str>) -> String {
    let condition = condition.map_or(String::new(), |condition| {
        format!("        github:\n          if: {condition}\n")
    });
    format!(
        "      {name}:\n        needs: [lint]\n{condition}        steps:\n          \
         - run: {{ name: {name}, command: echo {name} }}\n"
    )
}

#[test]
fn a_job_that_reads_the_failed_planner_skips_without_failing_the_gate() {
    let run = crashed(&format!(
        "{}{}",
        after_lint("cleanup", Some("'!failure()'")),
        after_lint("report", Some("'!cancelled() && success()'")),
    ));
    assert_eq!(run.job("lint").result, Outcome::Success, "{run}");
    for job in ["cleanup", "report"] {
        assert_eq!(run.job(job).result, Outcome::Skipped, "{job}\n{run}");
    }
    green(&run);
}

/// The control: a plain job after lint runs, and the gate passes.
#[test]
fn a_plain_job_after_a_planned_one_runs_when_the_planner_fails() {
    let run = crashed(&after_lint("after", None));
    assert_eq!(run.job("after").result, Outcome::Success, "{run}");
    green(&run);
}
