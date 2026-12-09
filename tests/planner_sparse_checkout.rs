//! Fast defaults, PR 2c: with `planner: { checkout: sparse }`, the planner checks out sparse and
//! blobless (the config's folder, `.cigen/` and `.github/cigen/`, with the root's files), and still
//! plans every job as a full checkout would. Without it, the planner checks out in full. Each
//! job's own full checkout hashes the same as the planner did (`green` fails on a "differs from
//! the plan" warning), a pass skips, and a change to a file the planner's checkout left out runs
//! the jobs that read it.
//!
//! The clones here are blobless but not shallow: a shallow blobless clone over `file://` can't
//! fetch a blob later (git's local transport answers "did not send all necessary objects"),
//! while one from GitHub over HTTPS can. Such a clone fails open, every job running.

mod support;

use cigen_mockci::Outcome;
use support::fixture_repo::FixtureRepo;
use support::planner::{
    PLANNED, break_planner, change, fixture, fixture_with_top, green, ran, run,
};
use support::skip::{WORKFLOW, push, simulator};

/// The fixture, its planner checking out sparse.
fn sparse_fixture() -> FixtureRepo {
    fixture_with_top("planner:\n  checkout: sparse\n", "", "", "")
}

/// The planner job's text in the fixture's workflow.
fn planner_text(repo: &FixtureRepo) -> String {
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let plan = workflow.split("\n  cigen_plan:\n").nth(1).unwrap();
    plan.split("\n  cigen_gate:\n").next().unwrap().to_string()
}

#[test]
fn without_the_setting_the_planner_checks_out_in_full() {
    let plan = planner_text(&fixture());
    assert!(
        !plan.contains("sparse-checkout") && !plan.contains("filter:"),
        "{plan}"
    );
    assert!(!plan.contains("CIGEN_CHECKOUT_TOKEN"), "{plan}");
}

#[test]
fn the_planner_checkout_is_sparse_and_blobless_with_the_token_for_fetches() {
    let repo = sparse_fixture();
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let plan = workflow.split("\n  cigen_plan:\n").nth(1).unwrap();
    let plan = plan.split("\n  cigen_gate:\n").next().unwrap();
    assert!(
        plan.contains("filter: blob:none")
            && plan.contains("sparse-checkout: |-\n          .cigen\n          .github/cigen\n"),
        "{plan}"
    );
    assert!(
        plan.contains("CIGEN_CHECKOUT_TOKEN: ${{ github.token }}"),
        "{plan}"
    );
    // Only the planner: a job's own checkout stays whole.
    let build = workflow.split("\n  build:\n").nth(1).unwrap();
    let build = build.split("\n  test:\n").next().unwrap();
    assert!(
        !build.contains("sparse-checkout") && !build.contains("filter:"),
        "{build}"
    );
}

#[test]
fn a_sparse_planner_skips_a_pass_and_runs_a_change_it_left_off_the_disk() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = sparse_fixture();
    // The planner fails unless its checkout left the jobs' files out, and kept the config.
    let sha = break_planner(
        &repo,
        "        cigen plan --github-hashes",
        "        test ! -e src/build.sh && test ! -e tests/test.sh && test -f .cigen/config.yml\n        \
         cigen plan --github-hashes",
    );
    let mut sim = simulator(&repo);

    let first = run(&mut sim, &push(&sha));
    green(&first);
    assert_eq!(first.job("cigen_plan").result, Outcome::Success, "{first}");
    assert_eq!(ran(&first), PLANNED, "{first}");

    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert!(ran(&again).is_empty(), "{again}");

    // `tests/test.sh` is outside the sparse set, and only `test` reads it.
    let sha = change(&repo, "tests/test.sh", "echo testing again\n");
    let changed = run(&mut sim, &push(&sha));
    green(&changed);
    assert_eq!(
        changed.job("cigen_plan").result,
        Outcome::Success,
        "{changed}"
    );
    assert_eq!(ran(&changed), ["build", "test"], "{changed}");

    let sha = change(&repo, "docs/build.sh", "echo more docs\n");
    let docs = run(&mut sim, &push(&sha));
    green(&docs);
    assert_eq!(ran(&docs), ["docs"], "{docs}");
}
