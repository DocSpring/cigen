//! `always_run: true` on CircleCI (#35): the setup job never looks the job up, so the continued
//! config keeps it on every pipeline, while the job that needs it still skips on its pass.

use crate::support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      \
         build:\n        image: cimg/base:current\n        always_run: true\n        \
         inputs: ['src/**']\n        steps:\n          \
         - run: { name: Build, command: sh src/build.sh }\n      \
         test:\n        image: cimg/base:current\n        needs: [build]\n        \
         inputs: ['tests/**']\n        steps:\n          \
         - run: { name: Run tests, command: sh tests/test.sh }\n",
    )
    .write("src/build.sh", "echo building\n")
    .write("tests/test.sh", "echo testing\n")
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
fn it_runs_on_every_pipeline_while_the_job_needing_it_skips() {
    let repo = fixture();
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let sha = repo.commit("initial");

    let report = run_green(&mut sim, &sha);
    assert!(report.ran("build") && report.ran("test"), "{report}");

    let report = run_green(&mut sim, &sha);
    assert!(report.ran("build"), "{report}");
    assert!(!report.ran("test"), "{report}");
}
