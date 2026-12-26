//! A producer that runs hands its outputs to the jobs that need it in a run artifact, on every
//! trigger, and saves them as its pass record (sc-9471). A re-run of failed jobs downloads what
//! the producer uploaded in an earlier attempt; a deleted or expired artifact fails the
//! dependent with the cause and the fix; a producer that didn't make an output fails before it
//! can pass.

mod support;

use cigen_mockci::Outcome;
use support::artifacts::{
    ARTIFACT, BUILD, ENTRIES, fixture, fixture_with, ran, started, test_log, unpack_error,
};
use support::planner::{change, green, run};
use support::skip::{WORKFLOW, push, simulator};

#[test]
fn a_rerun_of_failed_jobs_downloads_what_the_producer_uploaded_in_an_earlier_attempt() {
    let (repo, mut sim) = started();
    sim.runner_env("FAIL_TESTS", "1");
    let report = run(
        &mut sim,
        &push(&change(&repo, "src/app.txt", "version two\n")),
    );
    assert_eq!(ran(&report), ["build", "test"], "{report}");
    assert_eq!(report.job("test").result, Outcome::Failure, "{report}");
    sim.runner_env("FAIL_TESTS", "");
    let rerun = sim.rerun_failed(&report).unwrap();
    green(&rerun);
    assert_eq!(rerun.attempt, 2);
    // `build` kept attempt 1's result, so `test` takes attempt 1's artifact.
    assert!(
        rerun
            .job("build")
            .steps
            .iter()
            .all(|step| step.name != "Build" || step.log.is_empty())
    );
    assert!(
        test_log(&rerun).contains("dist holds version two"),
        "{rerun}"
    );
}

#[test]
fn a_deleted_artifact_fails_the_dependent_with_the_cause_and_the_fix() {
    let (repo, mut sim) = started();
    sim.delete_artifact_before("test", ARTIFACT);
    let report = run(
        &mut sim,
        &push(&change(&repo, "src/app.txt", "version two\n")),
    );
    let log = unpack_error(&report);
    for says in [
        "test uses the outputs of build, which ran in this run, but its run artifact (cigen-outputs-build) is gone",
        "kept for a day",
        "Re-run all jobs",
    ] {
        assert!(log.contains(says), "lacks {says:?}:\n{log}");
    }
}

#[test]
fn a_rerun_saves_a_fresh_entry() {
    let (repo, mut sim) = started();
    let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
    let rerun = sim.rerun_all(&report).unwrap();
    green(&rerun);
    assert_eq!(ran(&rerun), ["build", "test"], "{rerun}");
    // The first run's entry, and the rerun's under the same hash: keys are immutable, so it
    // took a key of its own.
    assert_eq!(sim.evict_cache_entries(ENTRIES).unwrap(), 2);
}

#[test]
fn a_producer_that_doesnt_make_an_output_fails_and_saves_nothing() {
    for build in [
        "          - run: { name: Build, command: 'mkdir -p dist && cp src/app.txt dist/' }\n",
        "          - run: { name: Build, command: 'mkdir -p dist out && cp src/app.txt dist/' }\n",
    ] {
        let repo = fixture(build);
        let mut sim = simulator(&repo);
        let report = run(&mut sim, &push(&repo.commit("initial")));
        let job = report.job("build");
        assert_eq!(job.result, Outcome::Failure, "{report}");
        let log = job.step("Pack the job's outputs").log.clone();
        assert!(
            log.contains("build lists out in artifacts:, but its steps made no file there that git doesn't track"),
            "{log}"
        );
        assert_eq!(sim.evict_cache_entries(ENTRIES).unwrap(), 0);
    }
}

#[test]
fn a_producer_whose_output_is_a_symlink_fails() {
    let build = "          - run: { name: Build, command: sh src/link.sh }\n";
    let repo = fixture_with(
        build,
        &[(
            "src/link.sh",
            "mkdir -p dist real/sub && cp src/app.txt dist/ && touch real/sub/made && ln -s real out\n",
        )],
    );
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &push(&repo.commit("initial")));
    let log = report
        .job("build")
        .step("Pack the job's outputs")
        .log
        .clone();
    assert!(
        log.contains("are, are under, or hold a symlink (out)"),
        "{log}"
    );
    assert!(log.contains("List what the link points to"), "{log}");
}

/// In `test`, the outputs arrive after the checkout and are checked before the step that reads
/// them.
#[test]
fn the_outputs_follow_the_checkout_and_the_check_precedes_the_jobs_steps() {
    let repo = fixture(BUILD);
    let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let steps = workflow["jobs"]["test"]["steps"].as_sequence().unwrap();
    let position = |name: &str| {
        steps
            .iter()
            .position(|step| {
                step["name"] == name
                    || (name == "checkout"
                        && step["uses"]
                            .as_str()
                            .is_some_and(|uses| uses.starts_with("actions/checkout@")))
            })
            .unwrap_or_else(|| panic!("no `{name}`: {steps:#?}"))
    };
    let order = [
        "checkout",
        // The `outputs-get` action: download, restore, unpack and check (`outputs_get_flags.rs`).
        "Get build's outputs",
        "Run tests",
    ]
    .map(position);
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{steps:#?}");
}
