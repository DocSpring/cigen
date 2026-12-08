//! #422: a CircleCI job whose `TMPDIR` isn't `/tmp` (a macOS executor sets its own, and a job's
//! `environment:` can) still hashes, records its pass and skips. cigen's steps write their
//! state to the literal `/tmp` that its cache, workspace and `checksum` paths read, never under
//! `$TMPDIR`: there, the gate's `persist_to_workspace` found nothing and failed every job.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

fn fixture(tmpdir: &std::path::Path) -> FixtureRepo {
    let repo = FixtureRepo::new();
    let job = format!(
        "image: cimg/base:current\ninputs: \"src/**\"\nenv:\n  TMPDIR: {}\nsteps:\n  - run:\n      \
         name: Build\n      command: sh src/build.sh\n",
        tmpdir.display()
    );
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(".cigen/workflows/ci/jobs/build.yml", &job)
        .write("src/build.sh", "echo building\n")
        .generate();
    repo
}

fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let report = sim
        .run_circleci(&Event::Push {
            branch: "main".into(),
            sha: sha.into(),
        })
        .expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

#[test]
fn a_job_whose_tmpdir_isnt_tmp_records_its_pass_and_skips() {
    let tmpdir = tempfile::tempdir().unwrap();
    let repo = fixture(tmpdir.path());
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let first = repo.commit("initial");

    let report = run(&mut sim, &first);
    assert!(report.ran("build"), "{report}");
    assert_eq!(report.job("build").result, Outcome::Success, "{report}");

    let report = run(&mut sim, &first);
    assert!(
        !report.ran("build"),
        "the recorded pass skips the job\n{report}"
    );

    repo.write("src/build.sh", "echo building more\n");
    let changed = repo.commit("change an input");
    let report = run(&mut sim, &changed);
    assert!(
        report.ran("build"),
        "a changed input runs the job\n{report}"
    );
}
