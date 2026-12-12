//! A consumer of a producer the plan skipped, on CircleCI, in mockci: the setup job passes
//! `--restores` for the edge, the producer skips on its pass, and the consumer restores the
//! producer's outputs from the entry the producer saved beside its pass (DIRECTION.md,
//! "Restoring a skipped producer's outputs"). The restore never lets a job run without its
//! need's outputs: an evicted entry fails the consumer with the fix, and an evicted pass runs the
//! producer.

mod support;

use cigen_mockci::Outcome;
use support::circleci_outputs::{BUILDS, OUTPUTS, fixture, got, has_step, run, run_on, simulator};

/// The first pipeline runs and records both jobs; the second changes only the tests.
fn second_run(evict: Option<&str>) -> cigen_mockci::PipelineReport {
    let repo = fixture(BUILDS);
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &repo.commit("initial"));
    assert_eq!(first.job("cigen_gate").result, Outcome::Success, "{first}");
    if let Some(prefix) = evict {
        assert!(
            sim.evict_cache_entries(prefix).unwrap() > 0,
            "nothing under {prefix}"
        );
    }
    repo.write(
        "tests/test.sh",
        "echo \"got: $(cat dist/app.txt)\" # changed\n",
    );
    run(&mut sim, &repo.commit("change the tests"))
}

#[test]
fn a_skipped_producer_s_outputs_are_restored() {
    let report = second_run(None);
    assert!(!report.ran("build") && report.ran("test"), "{report}");
    assert_eq!(got(&report), "one", "{report}");
    assert!(
        has_step(&report, "test", "Restore build's outputs"),
        "{report}"
    );
    assert!(
        !has_step(&report, "test", "Attaching Workspace"),
        "{report}"
    );
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
}

#[test]
fn a_producer_that_runs_hands_on_through_the_workspace_alone() {
    let repo = fixture(BUILDS);
    let mut sim = simulator(&repo);
    run(&mut sim, &repo.commit("initial"));
    repo.write("src/version", "two\n");
    let report = run(&mut sim, &repo.commit("change the version"));
    assert!(report.ran("build") && report.ran("test"), "{report}");
    // Nothing skips, so the plan leaves the config as it is: the restore's keys stay unfilled
    // and match nothing, and `test` unpacks what `build` just made.
    assert_eq!(got(&report), "two", "{report}");
}

#[test]
fn an_evicted_entry_fails_the_consumer_with_the_fix() {
    let report = second_run(Some(OUTPUTS));
    assert!(!report.ran("build"), "{report}");
    let test = report.job("test");
    assert_eq!(test.result, Outcome::Failure, "{report}");
    let log = &test.step("Unpack build's outputs").log;
    assert!(log.contains("build's outputs are missing"), "{log}");
    assert!(
        log.contains("which the plan skipped on its pass for hash"),
        "{log}"
    );
    assert!(log.contains("skip_cache"), "{log}");
    assert_ne!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
}

#[test]
fn an_evicted_pass_runs_the_producer() {
    let report = second_run(Some("cigen-pass-v2-build-"));
    assert!(report.ran("build") && report.ran("test"), "{report}");
    assert_eq!(got(&report), "one", "{report}");
}

/// A branch reuses the default branch's pass, so it restores the default branch's entry.
#[test]
fn a_branch_restores_the_default_branch_s_entry() {
    let repo = fixture(BUILDS);
    let mut sim = simulator(&repo);
    run(&mut sim, &repo.commit("initial"));
    repo.write(
        "tests/test.sh",
        "echo \"got: $(cat dist/app.txt)\" # changed\n",
    );
    let report = run_on(&mut sim, "feature/x", &repo.commit("change the tests"));
    assert!(!report.ran("build") && report.ran("test"), "{report}");
    assert_eq!(got(&report), "one", "{report}");
}
