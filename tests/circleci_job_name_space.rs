//! A CircleCI job whose id holds a space (`x y`, from `.cigen/workflows/ci/jobs/x y.yml`) runs
//! as `x_y`, but `cigen hash` knows it by its config id, `x y`, which is quoted wherever a shell
//! reads it: `cigen hash --job` in the job's hash step and its recorder's, and `cigen plan --job`
//! in the setup job. Unquoted, the hash step failed with
//! "unexpected argument 'y'", so the pass was never recorded and the job ran every time.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

/// Runs in two containers, so a recorder (`cigen_record_x_y`) hashes it again and records it.
const PARALLEL: &str = "image: cimg/base:current\ninputs: \"src/**/*\"\ncircleci:\n  parallelism: 2\nsteps:\n  - run:\n      name: Test\n      command: echo testing\n";
/// Runs in one container and records its own pass.
const SINGLE: &str = "image: cimg/base:current\ninputs: \"src/**/*\"\nsteps:\n  - run:\n      name: Lint\n      command: echo linting\n";

fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    report
}

/// Whether `by` saved a pass for `job`.
fn saved(report: &PipelineReport, by: &str, job: &str) -> bool {
    let prefix = format!("cigen-pass-v2-{job}-");
    report.job(by).cache_events.iter().any(|event| {
        event.action == "save" && event.key.starts_with(&prefix) && event.result == "saved"
    })
}

#[test]
fn a_job_id_with_a_space_records_its_pass_and_skips_next_time() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(".cigen/workflows/ci/jobs/x y.yml", PARALLEL)
        .write(".cigen/workflows/ci/jobs/lint it.yml", SINGLE)
        .write("src/main.sh", "echo hi\n")
        .generate();
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let sha = repo.commit("initial");

    let report = run(&mut sim, &sha);
    for job in ["x_y", "cigen_record_x_y", "lint_it", "cigen_gate"] {
        assert_eq!(report.job(job).result, Outcome::Success, "{job}: {report}");
    }
    assert!(saved(&report, "cigen_record_x_y", "x_y"), "{report}");
    assert!(saved(&report, "lint_it", "lint_it"), "{report}");

    let report = run(&mut sim, &sha);
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    assert!(!report.ran("x_y") && !report.ran("lint_it"), "{report}");
}
