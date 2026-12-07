//! `cigen replay` and the jobs a job needs: a need that always runs, what each skip mode runs
//! when a job that needs a job runs, and jobs left out for a GitHub `if:` that doesn't hold on
//! every push.

use crate::support;

use support::fixture_repo::FixtureRepo;
use support::replay::{counts, report};
use support::replay_history::{DAY, START, config, five_commits, history, job};

#[test]
fn a_job_with_an_if_and_the_jobs_that_need_it_are_left_out() {
    let gated = "        github:\n          if: github.event_name == 'pull_request'\n";
    let jobs =
        job("preview", gated) + &job("comment", "        needs: [preview]\n") + &job("test", "");
    let report = report(
        five_commits(&config("github", "", &jobs)).path(),
        &["--last", "5"],
        &[],
    );
    assert_eq!(counts(&report, "test"), (1, 4));
    assert!(report["jobs"].get("preview").is_none());
    let left_out = &report["left_out_jobs"];
    assert!(
        left_out["preview"]
            .as_str()
            .unwrap()
            .contains("pull_request"),
        "{left_out}"
    );
    assert!(
        left_out["comment"]
            .as_str()
            .unwrap()
            .contains("needs `preview`"),
        "{left_out}"
    );
}

/// A job whose need has no `inputs` always runs: that need runs on every commit, and what it
/// makes can change each time.
#[test]
fn a_job_whose_need_always_runs_always_runs() {
    let floating = "      floating:\n        image: rust:latest\n        steps:\n          - run: make install\n";
    let jobs = floating.to_string() + &job("combine", "        needs: [floating]\n");
    let report = report(
        history(&config("github", "", &jobs)).path(),
        &["--last", "3"],
        &[],
    );
    assert_eq!(counts(&report, "combine"), (3, 0));
    assert_eq!(
        report["jobs"]["combine"]["always_runs_because"][0],
        "a job it needs always runs"
    );
}

/// c1 adds everything, c2 changes only `tests/`, c3 only the README: `test` (inputs `tests/**`,
/// needing `build`) runs on c2, and `build` (inputs `src/**`) passed before.
fn build_and_test(skip: &str) -> serde_json::Value {
    let jobs = format!(
        "{}{}",
        job("build", ""),
        job("test", "        needs: [build]\n").replace("['src/**']", "['tests/**']")
    );
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("github", skip, &jobs))
        .write("src/lib.rs", "v1")
        .write("tests/a.rs", "v1")
        .write("README.md", "v1");
    repo.commit_at("c1", START);
    repo.write("tests/a.rs", "v2");
    repo.commit_at("c2: tests only", START + DAY);
    repo.write("README.md", "v2");
    repo.commit_at("c3", START + 2 * DAY);
    report(repo.path(), &["--last", "3"], &[])
}

#[test]
fn under_the_planner_a_job_that_a_running_job_needs_runs_too() {
    // The planner runs every job a running job needs: build runs on c2 with test.
    let report = build_and_test("    skip: planner\n");
    assert_eq!(counts(&report, "test"), (2, 1));
    assert_eq!(counts(&report, "build"), (2, 1));
    assert_eq!(report["commits"][1]["skipped"], serde_json::json!([]));
}

#[test]
fn in_the_job_a_job_that_a_running_job_needs_still_skips() {
    // Each job checks its own pass: build skips on c2 though test runs.
    let report = build_and_test("");
    assert_eq!(counts(&report, "test"), (2, 1));
    assert_eq!(counts(&report, "build"), (1, 2));
}

#[test]
fn under_the_planner_a_job_it_leaves_out_runs_what_it_needs() {
    // test checks its own pass (`skip: in_job`), so the planner can't tell whether it runs:
    // build runs on every commit, while test still skips on c2 and c3.
    let jobs = format!(
        "{}{}",
        job("build", ""),
        job("test", "        needs: [build]\n        skip: in_job\n")
    );
    let report = report(
        history(&config("github", "    skip: planner\n", &jobs)).path(),
        &["--last", "3"],
        &[],
    );
    assert_eq!(counts(&report, "test"), (1, 2));
    assert_eq!(counts(&report, "build"), (3, 0));
}

#[test]
fn a_job_whose_if_holds_on_every_push_counts() {
    let on_push = "        github:\n          if: github.event_name != 'pull_request'\n";
    let actor = "        github:\n          if: github.actor != 'dependabot[bot]'\n";
    let jobs =
        job("publish", on_push) + &job("after", "        needs: [publish]\n") + &job("bots", actor);
    let report = report(
        five_commits(&config("github", "", &jobs)).path(),
        &["--last", "5"],
        &[],
    );
    assert_eq!(counts(&report, "publish"), (1, 4));
    assert_eq!(counts(&report, "after"), (1, 4));
    // Who pushed can't be told, so that job is left out, saying so.
    let left_out = &report["left_out_jobs"];
    assert!(
        left_out["bots"].as_str().unwrap().contains("may not hold"),
        "{left_out}"
    );
    assert!(left_out.get("publish").is_none(), "{left_out}");
}
