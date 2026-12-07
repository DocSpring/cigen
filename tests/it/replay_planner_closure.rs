//! Under `skip: planner`, `cigen replay` runs what the planner runs (`src/replay/planner.rs`):
//! a job that passed before runs when a job that needs it runs. That holds for a job replay
//! leaves out for its `if:` (the planner plans it whatever its `if:` says about the push), and for jobs in a
//! subdirectory or a stage, which replay names by config id and the planner by generated name.

use crate::support;

use support::fixture_repo::FixtureRepo;
use support::replay::{counts, report};

const DAY: i64 = 86_400;
const START: i64 = 1_767_225_600; // 2026-01-01
const IMAGE: &str =
    "image: 'rust:latest@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'";

/// c1 adds everything, c2 changes `tests/`, c3 the README, c4 `tests/` again.
fn four_commits(repo: &FixtureRepo) -> serde_json::Value {
    repo.write("src/lib.rs", "v1")
        .write("tests/a.rs", "v1")
        .write("README.md", "v1");
    repo.commit_at("c1", START);
    repo.write("tests/a.rs", "v2");
    repo.commit_at("c2: tests", START + DAY);
    repo.write("README.md", "v2");
    repo.commit_at("c3: readme", START + 2 * DAY);
    repo.write("tests/a.rs", "v3");
    repo.commit_at("c4: tests", START + 3 * DAY);
    report(repo.path(), &["--last", "4"], &[])
}

/// `b` (inputs `src/**`) and `c` (inputs `tests/**`, needs `b`, with `if:`), planned.
fn needed_by_a_job_with_if(condition: &str) -> serde_json::Value {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             b:\n        {IMAGE}\n        inputs: ['src/**']\n        steps:\n          - run: make b\n      \
             c:\n        {IMAGE}\n        inputs: ['tests/**']\n        needs: [b]\n        \
             github:\n          if: \"{condition}\"\n        steps:\n          - run: make c\n"
        ),
    );
    four_commits(&repo)
}

#[test]
fn a_job_left_out_for_an_if_false_on_a_push_runs_what_it_needs_every_time() {
    // `c` never runs on a push, so it never records a pass: the planner runs it, and so `b`,
    // on every push (GitHub then skips `c` for its `if:`).
    let report = needed_by_a_job_with_if("github.event_name == 'pull_request'");
    assert_eq!(counts(&report, "b"), (4, 0), "{report:#}");
}

#[test]
fn a_job_left_out_for_an_if_replay_cant_tell_runs_what_it_needs_every_time() {
    // Replay can't tell whether `c` runs on a push, so it takes `c` as never running, as the
    // planner would see it if it never recorded a pass: `b` runs on every push.
    let report = needed_by_a_job_with_if("github.actor != 'dependabot[bot]'");
    assert_eq!(counts(&report, "b"), (4, 0), "{report:#}");
}

#[test]
fn a_job_that_runs_only_for_one_actor_runs_what_it_needs_every_time() {
    let report = needed_by_a_job_with_if("github.actor == 'dependabot[bot]'");
    assert_eq!(counts(&report, "b"), (4, 0), "{report:#}");
}

#[test]
fn a_matrix_instance_whose_if_is_false_on_a_push_runs_what_it_needs_every_time() {
    // The `if:` is read per instance once the value is filled in: `c-mac` gets
    // `'mac' == 'linux'`, false on every push, so it never passes and `b` runs every time.
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             b:\n        {IMAGE}\n        inputs: ['src/**']\n        steps:\n          - run: make b\n      \
             c:\n        {IMAGE}\n        inputs: ['tests/**']\n        needs: [b]\n        \
             matrix:\n          os: [linux, mac]\n        \
             github:\n          if: \"matrix.os == 'linux'\"\n        steps:\n          - run: make c\n      \
             d:\n        {IMAGE}\n        inputs: ['src/**']\n        needs: [c]\n        steps:\n          - run: make d\n"
        ),
    );
    let report = four_commits(&repo);
    assert_eq!(counts(&report, "b"), (4, 0), "{report:#}");
    // `c-linux` holds on a push, so it counts, on its own.
    assert_eq!(counts(&report, "c-linux"), (4, 0), "{report:#}");
    assert!(report["jobs"].get("c-mac").is_none(), "{report:#}");
    // A job that needs a left-out instance is left out too.
    let left_out = &report["left_out_jobs"];
    assert!(
        left_out["d"].as_str().unwrap().contains("needs `c-mac`"),
        "{left_out}"
    );
}

/// A `skip: planner` workflow replay can't read as the planner would counts every run at each
/// commit as ran, and says so. Here the jobs hash, but the planner refuses `a`'s `if: 42`
/// (`cigen generate` refuses it too); without the rule, `a` would count (1,3) and `b` (3,1).
#[test]
fn a_planner_workflow_replay_cant_read_counts_every_run_as_ran() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/config.yml", "skip: planner\n")
        .write(
            ".cigen/workflows/ci/jobs/a.yml",
            &job("src/**", "github: { if: 42 }\n"),
        )
        .write(".cigen/workflows/ci/jobs/b.yml", &job("tests/**", ""));
    let report = four_commits(&repo);
    assert_eq!(counts(&report, "a"), (4, 0), "{report:#}");
    assert_eq!(counts(&report, "b"), (4, 0), "{report:#}");
    assert!(
        support::replay::notes(&report).contains("couldn't read a `skip: planner` workflow"),
        "{report:#}"
    );
}

fn job(inputs: &str, needs: &str) -> String {
    format!("{IMAGE}\ninputs: ['{inputs}']\n{needs}steps:\n  - run: make\n")
}

#[test]
fn a_job_in_a_subdirectory_runs_when_a_job_that_needs_it_runs() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/config.yml", "skip: planner\n")
        .write(".cigen/workflows/ci/jobs/build/b.yml", &job("src/**", ""))
        .write(
            ".cigen/workflows/ci/jobs/t.yml",
            &job("tests/**", "needs: [build/b]\n"),
        );
    let report = four_commits(&repo);
    assert_eq!(counts(&report, "t"), (3, 1), "{report:#}");
    assert_eq!(counts(&report, "build/b"), (3, 1), "{report:#}");
}

#[test]
fn a_job_in_a_stage_runs_when_a_job_in_a_stage_after_it_runs() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/config.yml",
            "skip: planner\nstages:\n  - name: pre\n  - name: post\n    needs: [pre]\n",
        )
        .write(".cigen/workflows/ci/jobs/pre/setup.yml", &job("src/**", ""))
        .write(
            ".cigen/workflows/ci/jobs/post/after.yml",
            &job("tests/**", ""),
        );
    let report = four_commits(&repo);
    assert_eq!(counts(&report, "post/after"), (3, 1), "{report:#}");
    assert_eq!(counts(&report, "pre/setup"), (3, 1), "{report:#}");
}
