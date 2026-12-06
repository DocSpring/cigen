//! A floating Rust channel resolved once per pipeline, in the plan (known problem 31): the plan
//! hands each job the manifest it hashed (`CIGEN_RUST_CHANNELS`), so a job that can't reach the
//! dist server still hashes what its plan did and can skip. The toolchain check before recording
//! is in `tests/it/floating_rust_toolchain_check.rs`; the fixtures are in `support::rust_planned`.

use crate::support;

use cigen_mockci::Simulator;
use support::rust_planned::*;
use support::skip::{WORKFLOW, push};

#[test]
fn a_planned_job_that_cant_reach_the_dist_server_hashes_its_plans_manifest() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    // The job's own environment points `cigen hash` at a dist server that isn't there; the
    // plan job's doesn't.
    let repo = project(
        "github",
        PLANNER,
        "        env:\n          CIGEN_RUST_DIST_URL: file:///nonexistent/rust-dist\n",
    );
    let server = dist(SHA_A);
    let mut sim = simulator(&repo, server.path(), server.path());
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(planned_ran(&first), "{first}");
    assert!(
        !log(&first).contains("couldn't be resolved"),
        "the job must not fetch the channel\n{first}"
    );
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        !planned_ran(&second),
        "the plan's manifest passed: skip\n{second}"
    );

    publish(server.path(), SHA_B);
    let third = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        planned_ran(&third),
        "a new stable must rerun the job\n{third}"
    );
}

#[test]
fn circleci_a_job_that_cant_reach_the_dist_server_hashes_its_plans_manifest() {
    let repo = project(
        "circleci",
        "",
        "        env:\n          CIGEN_RUST_DIST_URL: file:///nonexistent/rust-dist\n",
    );
    let server = dist(SHA_A);
    let mut sim = simulator(&repo, server.path(), server.path());
    let sha = repo.commit("initial");
    let run = |sim: &mut Simulator| support::circleci::run(sim, "main", &sha);

    let first = run(&mut sim);
    assert!(circleci_ran(&first), "{first}");
    assert!(
        !circleci_log(&first).contains("couldn't be resolved"),
        "the job must not fetch the channel\n{first}"
    );
    assert!(
        !circleci_ran(&run(&mut sim)),
        "the plan's manifest passed: skip"
    );

    publish(server.path(), SHA_B);
    assert!(
        circleci_ran(&run(&mut sim)),
        "a new stable must rerun the job"
    );
}

#[test]
fn hashing_patterns_ignores_a_planned_jobs_channels() {
    // A CircleCI planned job's environment holds `CIGEN_RUST_CHANNELS`; a step that hashes
    // patterns there must still work.
    let repo = project("circleci", "", "");
    let output = support::cigen()
        .args(["hash", "--pattern", "src/**"])
        .current_dir(repo.path())
        .env("CIGEN_RUST_CHANNELS", format!(r#"{{"stable":"{SHA_A}"}}"#))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
