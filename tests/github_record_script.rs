//! The shared record script (`.github/cigen/record.sh`) is what makes a pass: a job skips only
//! on a marker it wrote. If it writes nothing, the save step saves nothing (as GitHub's
//! `actions/cache/save` does when its path doesn't exist), and the job runs again.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: rust:latest\ninputs: [\"src/**\"]\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n",
        )
        .write("src/test.sh", "echo testing\n")
        .generate();
    repo
}

#[test]
fn the_record_script_makes_the_pass() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    let again = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&again), "{again}");
}

#[test]
fn a_record_script_that_writes_nothing_leaves_the_job_to_run_again() {
    let repo = fixture();
    repo.write(".github/cigen/record.sh", "true\n");
    let mut sim = simulator(&repo);
    let sha = repo.commit("a record script that records nothing");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    assert!(
        first
            .job("test")
            .step("Save skip cache")
            .log
            .contains(cigen_mockci::CACHE_PATH_MISSING),
        "{first}"
    );
    let again = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&again), "{again}");
}
