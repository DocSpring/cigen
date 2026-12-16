//! A tag pipeline in a config with commit flags on CircleCI: the flagged plan step runs every
//! job, as the plain one does (`tests/circleci_tag_pipelines.rs`), and still honours the
//! commit's flags.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci
flags:
  extra: { subject: '[extra]' }
workflows:
  ci:
    triggers:
      pushes: [main]
      tags: ['v**']
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Build, command: echo building }
      extra_tests:
        image: cimg/base:current
        run_if_flag: extra
        inputs: ['src/**']
        steps:
          - run: { name: Extra tests, command: echo extra }
";

fn run(sim: &mut Simulator, event: &Event) -> PipelineReport {
    let report = sim.run_circleci(event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

#[test]
fn a_tag_pipeline_with_commit_flags_runs_every_job_and_honours_the_flags() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/app.txt", "one\n")
        .generate();
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    let main = Event::Push {
        branch: "main".into(),
        sha: sha.clone(),
    };
    assert!(run(&mut sim, &main).ran("build"));
    assert!(!run(&mut sim, &main).ran("build"));
    let tag = |name: &str, sha: &str| Event::TagPush {
        tag: name.into(),
        sha: sha.into(),
    };
    let report = run(&mut sim, &tag("v1.0.0", &sha));
    assert!(report.ran("build"), "{report}");
    assert!(!report.ran("extra_tests"), "{report}");
    let plan = &report.job("setup").step("Plan jobs").log;
    assert!(plan.contains("A tag pipeline, so every job runs"), "{plan}");
    // A tagged commit whose subject sets the flag runs the job waiting for it too.
    repo.write("src/app.txt", "two\n");
    let flagged = repo.commit("[extra] Release");
    let report = run(&mut sim, &tag("v1.0.1", &flagged));
    assert!(report.ran("build") && report.ran("extra_tests"), "{report}");
}
