//! Issue #300: a CircleCI job on a Windows executor gets no skip flow. CircleCI hashes jobs in
//! its Linux setup job, whose checkout has LF text, while a Windows job checks out CRLF, so a
//! change that only changes line endings there wouldn't change the hash. The job runs on every
//! pipeline, and so does a job that needs it; a job beside them still skips.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use std::process::Command;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      \
     build:\n        image: cimg/base:current\n        inputs: ['src/**']\n        \
     circleci:\n          resource_class: windows.medium\n        steps:\n          \
     - run: { name: Build, command: sh src/build.sh }\n      \
     test:\n        image: cimg/base:current\n        needs: [build]\n        \
     inputs: ['tests/**']\n        steps:\n          \
     - run: { name: Run tests, command: sh tests/test.sh }\n      \
     lint:\n        image: cimg/base:current\n        inputs: ['lint/**']\n        steps:\n          \
     - run: { name: Lint, command: sh lint/lint.sh }\n";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/build.sh", "echo building\n")
        .write("tests/test.sh", "echo testing\n")
        .write("lint/lint.sh", "echo linting\n")
        .generate();
    repo
}

fn run_green(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

#[test]
fn a_windows_job_and_the_jobs_behind_it_run_on_every_pipeline() {
    let repo = fixture();
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let sha = repo.commit("initial");
    let report = run_green(&mut sim, &sha);
    assert!(report.ran("build") && report.ran("test") && report.ran("lint"));

    let report = run_green(&mut sim, &sha);
    assert!(report.ran("build") && report.ran("test"), "{report}");
    assert!(!report.ran("lint"), "{report}");

    // A commit that only changes line endings on Windows checkouts: on CircleCI's Linux setup
    // job the files hash the same, so only running every time keeps it from skipping.
    repo.write(".gitattributes", "*.sh text eol=crlf\n");
    let sha = repo.commit("crlf scripts");
    let report = run_green(&mut sim, &sha);
    assert!(report.ran("build") && report.ran("test"), "{report}");
}

#[test]
fn generate_warns_about_it() {
    let repo = fixture();
    let output = Command::new(env!("CARGO_BIN_EXE_cigen"))
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .expect("run cigen generate");
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(
            "job `build` runs on a CircleCI Windows executor, so it can't skip, nor can the job with `inputs` that needs it"
        ),
        "{stderr}"
    );
}
