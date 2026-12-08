//! A planned GitHub matrix job with modules checks its toolchains in each entry before saying it
//! passed (`cigen check-toolchains`). The entries' outputs merge, and an entry that writes nothing
//! never replaces another's value, whatever order they finish in (probe run 47868417683), so
//! one entry that passed its check would make the job's `cigen_passed` `true` for all of them.
//! An entry whose check fails also writes `cigen_unchecked=true`, and the gate records no unit
//! pass: the job, still succeeding, runs again next time rather than skipping on a toolchain
//! its hash didn't cover.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::rust_planned::*;
use support::skip::{WORKFLOW, push};

/// The test job as a matrix of `shards`, one at a time so they finish in order, with fail-fast
/// off.
fn matrix(shards: &[&str]) -> String {
    format!(
        "        github:\n          strategy:\n            fail-fast: false\n            \
         max-parallel: 1\n            matrix:\n              shard: [{}]\n",
        shards.join(", ")
    )
}

/// A step that deletes the toolchains file the hash step wrote, in entry `shard` only, so its
/// check fails (`DELETES_THE_TOOLCHAINS_FILE`).
fn unchecked_in(shard: &str) -> String {
    format!(
        "          - run:\n              name: Lose the toolchains in one entry\n              \
         command: '[ \"${{{{ matrix.shard }}}}\" != {shard} ] || rm -f .cigen/toolchains.json \
         \"$RUNNER_TEMP/cigen-toolchains.json\"'\n"
    )
}

fn entry_ran(run: &RunReport, shard: &str) -> bool {
    run.job("test").entry(&format!("test ({shard})")).ran(TESTS)
}

#[test]
fn an_entry_that_fails_its_check_records_no_unit_pass() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for (what, shards, unchecked) in [
        (
            "the unchecked entry finishes first",
            &["a", "b", "c"][..],
            "a",
        ),
        (
            "the unchecked entry finishes last",
            &["a", "b", "c"][..],
            "c",
        ),
        (
            "one unchecked entry among many",
            &["a", "b", "c", "d", "e", "f"][..],
            "d",
        ),
    ] {
        let repo = project_with("github", PLANNER, &matrix(shards), &unchecked_in(unchecked));
        let server = dist(SHA_A);
        let mut sim = simulator(&repo, server.path(), server.path());
        let sha = repo.commit("initial");

        let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
        support::planner::green(&first);
        let job = first.job("test");
        assert_eq!(job.result, Outcome::Success, "{what}\n{first}");
        // The merged marker says the job passed, and the unchecked entry says otherwise.
        assert_eq!(
            job.outputs.get("cigen_passed").map(String::as_str),
            Some("true"),
            "{what}\n{first}"
        );
        assert_eq!(
            job.outputs.get("cigen_unchecked").map(String::as_str),
            Some("true"),
            "{what}\n{first}"
        );
        assert!(
            !first.job("cigen_gate").ran("Record test"),
            "{what}: the gate recorded a matrix with an unchecked entry\n{first}"
        );

        let next = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert_ne!(
            next.job("test").result,
            Outcome::Skipped,
            "{what}: skipped on a toolchain its hash didn't cover\n{next}"
        );
        assert!(entry_ran(&next, unchecked), "{what}\n{next}");
    }
}

/// The other side: when every entry passes its check, nothing writes `cigen_unchecked`, the
/// gate records the unit, and the next run plan-skips the job.
#[test]
fn a_matrix_whose_entries_all_pass_their_checks_records_the_unit() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = project_with("github", PLANNER, &matrix(&["a", "b", "c"]), "");
    let server = dist(SHA_A);
    let mut sim = simulator(&repo, server.path(), server.path());
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    support::planner::green(&first);
    assert_eq!(
        first
            .job("test")
            .outputs
            .get("cigen_unchecked")
            .filter(|value| !value.is_empty()),
        None,
        "{first}"
    );
    assert!(first.job("cigen_gate").ran("Record test"), "{first}");
    let next = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_eq!(next.job("test").result, Outcome::Skipped, "{next}");
}
