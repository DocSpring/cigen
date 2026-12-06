//! A job's generated name isn't always its config id: a job in a subdirectory (`build/test`)
//! is named `test`, or `build_test` with `stage_prefix`. Its hash step must still name the
//! config id, which is all `cigen hash --job` knows, or it fails and the job never skips.

use crate::support;

use cigen_mockci::Outcome;
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator};

fn fixture(workflow_config: Option<&str>) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n").write(
        ".cigen/workflows/ci/jobs/build/test.yml",
        "image: rust:latest\ninputs: [\"src/**\"]\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n",
    )
    .write("src/test.sh", "echo testing\n");
    if let Some(config) = workflow_config {
        repo.write(".cigen/workflows/ci/config.yml", config);
    }
    repo.generate();
    repo
}

/// Runs, skips when nothing changed, and runs again when an input changes.
fn skips_and_runs(repo: &FixtureRepo, job: &str) {
    let mut sim = simulator(repo);
    let ran = |sim: &mut cigen_mockci::Simulator, sha: &str| {
        let run = sim.run(WORKFLOW, &push(sha)).unwrap();
        let report = run.job(job);
        assert_eq!(report.result, Outcome::Success, "{run}");
        assert_ne!(report.ran(TEST_STEP), report.ran(SKIP_STEP), "{run}");
        report.ran(TEST_STEP)
    };
    let first = repo.commit("initial");
    assert!(ran(&mut sim, &first));
    assert!(!ran(&mut sim, &first));

    repo.write("src/test.sh", "echo testing more\n");
    let changed = repo.commit("change an input");
    assert!(ran(&mut sim, &changed));
}

#[test]
fn a_job_in_a_subdirectory_skips_and_runs() {
    skips_and_runs(&fixture(None), "test");
}

#[test]
fn a_stage_prefixed_job_skips_and_runs() {
    skips_and_runs(&fixture(Some("stage_prefix: true\n")), "build_test");
}
