//! A job the planner leaves out (it has no inputs) that runs `after` a planned job, and the jobs
//! that need it, run whether that job's plan is `run` or `skip`. They wait for `cigen_plan` too:
//! GitHub's `needs` context holds only a job's own needs, so without it the condition that
//! accepts a planned `skip` read nothing, and the left-out job never ran when the job it runs
//! after skipped, while the gate still passed.

use crate::support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::planner::{change, green, run};
use support::skip::{push, simulator};

/// `lint` is planned; `images` has no inputs and runs after it; `deploy` needs `images`.
fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         lint:\n        inputs: ['src/**']\n        steps:\n          \
         - run: { name: Lint, command: sh src/lint.sh }\n      \
         images:\n        after: [lint]\n        steps:\n          \
         - run: { name: Images, command: echo images }\n      \
         deploy:\n        needs: [images]\n        steps:\n          \
         - run: { name: Deploy, command: echo deploy }\n",
    )
    .write("src/lint.sh", "echo lint\n")
    .generate();
    repo
}

fn worked(run: &RunReport, job: &str, step: &str) -> bool {
    let job = run.job(job);
    job.result == Outcome::Success
        && job
            .steps
            .iter()
            .any(|report| report.name == step && report.outcome == Outcome::Success)
}

fn started() -> (FixtureRepo, Simulator) {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &push(&repo.commit("initial")));
    green(&first);
    for (job, step) in [("lint", "Lint"), ("images", "Images"), ("deploy", "Deploy")] {
        assert!(worked(&first, job, step), "{job}\n{first}");
    }
    (repo, sim)
}

#[test]
fn a_left_out_job_after_a_job_the_plan_skips_still_runs() {
    let (repo, mut sim) = started();
    let sha = change(&repo, "README.md", "unrelated\n");
    let report = run(&mut sim, &push(&sha));
    green(&report);
    assert_eq!(report.job("lint").result, Outcome::Skipped, "{report}");
    assert!(report.job("lint").steps.is_empty(), "{report}");
    assert!(
        worked(&report, "images", "Images"),
        "images didn't run\n{report}"
    );
    assert!(
        worked(&report, "deploy", "Deploy"),
        "deploy didn't run\n{report}"
    );
}

#[test]
fn a_left_out_job_after_a_job_that_runs_still_runs() {
    let (repo, mut sim) = started();
    let sha = change(&repo, "src/lint.sh", "echo lint again\n");
    let report = run(&mut sim, &push(&sha));
    green(&report);
    for (job, step) in [("lint", "Lint"), ("images", "Images"), ("deploy", "Deploy")] {
        assert!(worked(&report, job, step), "{job}\n{report}");
    }
}

#[test]
fn a_left_out_job_after_a_job_that_fails_doesnt_run_and_the_gate_fails() {
    let (repo, mut sim) = started();
    let sha = change(&repo, "src/lint.sh", "exit 1\n");
    let report = run(&mut sim, &push(&sha));
    assert_eq!(report.job("lint").result, Outcome::Failure, "{report}");
    assert_eq!(report.job("images").result, Outcome::Skipped, "{report}");
    assert_eq!(report.job("deploy").result, Outcome::Skipped, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
}
