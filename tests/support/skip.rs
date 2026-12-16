//! Helpers for end-to-end skip tests: run a generated workflow in mockci and say whether the
//! test job did its work or skipped.

use super::fixture_repo::FixtureRepo;
use cigen_mockci::{Event, Outcome, RunReport, Simulator};

pub const WORKFLOW: &str = ".github/workflows/ci.yml";
pub const TEST_STEP: &str = "Run tests";
pub const SKIP_STEP: &str = "Skip job (cached)";

/// A simulator for `repo` whose runner downloads cigen from a local copy of its release.
pub fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &super::release::release_url())
        .runner_env("CIGEN_RUST_DIST_URL", &super::rust_dist_url())
        .runner_env("CIGEN_NODE_DIST_URL", &super::node_dist_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &super::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &super::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &super::action_files_url());
    sim
}

pub fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

/// True when the test job did its work; false when it skipped. Fails on anything else.
pub fn tests_ran(run: &RunReport) -> bool {
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert_ne!(job.ran(TEST_STEP), job.ran(SKIP_STEP), "{run}");
    job.ran(TEST_STEP)
}
