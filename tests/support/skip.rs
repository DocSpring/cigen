//! Helpers for end-to-end skip tests: run a generated workflow in mockci and say whether the
//! test job did its work or skipped.

use super::fixture_repo::FixtureRepo;
use cigen_mockci::{Event, Outcome, RunReport, Simulator};

pub const WORKFLOW: &str = ".github/workflows/ci.yml";
pub const TEST_STEP: &str = "Run tests";
pub const SKIP_STEP: &str = "Skip job (cached)";

/// A simulator for `repo` with the cigen binary in place, as a prebuilt image would have it.
pub fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.provide_file(".cigen/bin/cigen", env!("CARGO_BIN_EXE_cigen"));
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
