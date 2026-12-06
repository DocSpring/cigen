//! On CircleCI, as on GitHub (`tests/it/skip_job_ids.rs`): a job in a subdirectory (`build/test`)
//! is generated as `test`, or `build_test` with `stage_prefix`. The setup job and the job itself
//! must hash it by its config id, and file its hash and pass under the name it runs as, or it
//! fails, or never skips.

use crate::support;

use cigen_mockci::{Outcome, PipelineReport, Simulator};
use support::circleci::push_to;
use support::fixture_repo::FixtureRepo;

fn fixture(workflow_config: Option<&str>) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n").write(
        ".cigen/workflows/ci/jobs/build/test.yml",
        "image: cimg/base:current\ninputs: [\"src/**\"]\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n",
    )
    .write("src/test.sh", "echo testing\n");
    if let Some(config) = workflow_config {
        repo.write(".cigen/workflows/ci/config.yml", config);
    }
    repo.generate();
    repo
}

fn run_green(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let report = sim
        .run_circleci(&push_to("main", sha))
        .expect("run the pipeline");
    for job in ["setup", "cigen_gate"] {
        assert_eq!(report.job(job).result, Outcome::Success, "{report}");
    }
    report
}

/// Runs, skips when nothing changed, and runs again when an input changes.
fn skips_and_runs(repo: &FixtureRepo, job: &str) {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let first = repo.commit("initial");
    assert!(run_green(&mut sim, &first).ran(job));
    let report = run_green(&mut sim, &first);
    assert!(!report.ran(job), "{report}");

    repo.write("src/test.sh", "echo testing more\n");
    let changed = repo.commit("change an input");
    assert!(run_green(&mut sim, &changed).ran(job));
}

#[test]
fn a_job_in_a_subdirectory_skips_and_runs() {
    skips_and_runs(&fixture(None), "test");
}

#[test]
fn a_stage_prefixed_job_skips_and_runs() {
    skips_and_runs(&fixture(Some("stage_prefix: true\n")), "build_test");
}
