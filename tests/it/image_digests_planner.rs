//! A moving image tag under the planner (`skip: planner`): the plan resolves each tag when it
//! plans, and each job resolves it again when it hashes. When the tag moves between the two,
//! the job's own hash differs from the plan's, so it runs and records its pass under its own
//! hash, as for any hash that differs from the plan.

use crate::support;

use cigen_mockci::{Outcome, RunReport};
use support::planner::{fixture_with, run};
use support::registry::digest;
use support::skip::{push, simulator};

/// A `CIGEN_IMAGE_DIGESTS` file that gives every image `digest`.
fn digests(dir: &std::path::Path, name: &str, digest: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, format!("{{\"*\": \"{digest}\"}}")).unwrap();
    format!("file://{}", path.display())
}

fn test_ran(run: &RunReport) -> bool {
    match run.job("test").result {
        Outcome::Success | Outcome::Failure | Outcome::Cancelled => true,
        Outcome::Skipped => false,
    }
}

fn hash_differs_warning(run: &RunReport) -> Option<String> {
    run.job("test")
        .steps
        .iter()
        .map(|step| &step.log)
        .find(|log| log.contains("cigen hash differs from the plan"))
        .cloned()
}

#[test]
fn a_tag_that_moves_after_the_plan_runs_the_job_under_its_own_hash() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (
        digests(dir.path(), "a.json", &digest('a')),
        digests(dir.path(), "b.json", &digest('b')),
    );
    // The plan sees `rust:latest` at a; `test`'s own hash step sees it at b, as when the tag
    // moves while the plan's jobs wait for runners.
    let repo = fixture_with(
        &format!("        env:\n          CIGEN_IMAGE_DIGESTS: {b}\n"),
        "",
    );
    let mut sim = simulator(&repo);
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &a);
    let sha = repo.commit("initial");

    let first = run(&mut sim, &push(&sha));
    assert!(test_ran(&first), "{first}");
    let warning = hash_differs_warning(&first).expect("test hashed differently from the plan");
    assert!(
        warning.contains("Its image tags (rust:latest) may have moved"),
        "{warning}"
    );

    // The plan now sees b too: test's pass was recorded under its own (b) hash, so it skips.
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &b);
    let second = run(&mut sim, &push(&sha));
    assert!(
        !test_ran(&second),
        "test recorded its pass under its b hash\n{second}"
    );

    // Back to a: no pass was ever recorded under test's a hash, so it runs.
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &a);
    let third = run(&mut sim, &push(&sha));
    assert!(test_ran(&third), "{third}");
}
