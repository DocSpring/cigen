//! A commit flag's pipeline parameter (`flags: { weekly: { parameter: weekly } }`), end to end in
//! mockci: a pipeline started with the parameter `true` sets the flag, a scheduled one included,
//! where the commit's subject is ignored. A job waiting for the flag still skips on a pass.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport, Simulator};
use serde_json::json;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci
flags:
  run_all: { subject: '[run all]', parameter: run_all_jobs }
  weekly: { parameter: weekly }
workflows:
  ci:
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Build, command: sh src/build.sh }
      arm:
        image: cimg/base:current
        run_if_flag: [run_all, weekly]
        inputs: ['src/**']
        steps:
          - run: { name: Arm, command: sh src/arm.sh }
";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/build.sh", "echo build\n")
        .write("src/arm.sh", "echo arm\n")
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

fn schedule(sha: &str) -> Event {
    Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
        sha: sha.into(),
    }
}

fn run(sim: &mut Simulator, event: &Event, given: serde_json::Value) -> PipelineReport {
    let serde_json::Value::Object(parameters) = given else {
        panic!("parameters must be an object")
    };
    let report = sim
        .run_circleci_with(event, parameters)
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
fn a_parameter_sets_its_flag_on_a_push() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("Fix a typo");
    let plain = run(&mut sim, &push(&sha), json!({}));
    assert!(plain.ran("build") && !plain.ran("arm"), "{plain}");

    let weekly = run(&mut sim, &push(&sha), json!({ "weekly": true }));
    assert!(weekly.ran("arm"), "{weekly}");

    // A flag with a subject and a parameter takes either.
    repo.write("src/arm.sh", "echo arm again\n");
    let sha = repo.commit("Change arm");
    let by_parameter = run(&mut sim, &push(&sha), json!({ "run_all_jobs": true }));
    assert!(by_parameter.ran("arm"), "{by_parameter}");
}

/// A scheduled pipeline ignores the commit's subject, but a parameter the schedule passes
/// counts: the weekly schedule runs the job, and a schedule without it doesn't.
#[test]
fn a_parameter_counts_in_a_scheduled_pipeline() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("Again [run all]");
    let nightly = run(&mut sim, &schedule(&sha), json!({}));
    assert!(nightly.ran("build") && !nightly.ran("arm"), "{nightly}");

    let weekly = run(&mut sim, &schedule(&sha), json!({ "weekly": true }));
    assert!(weekly.ran("arm"), "{weekly}");
}

/// A job waiting for a flag set by a parameter skips on a pass like any other job: the flag only
/// lets it into the pipeline.
#[test]
fn a_job_whose_flag_is_set_still_skips_on_a_pass() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let first = run(
        &mut sim,
        &push(&repo.commit("initial")),
        json!({ "weekly": true }),
    );
    assert!(first.ran("arm"), "{first}");

    let again = run(
        &mut sim,
        &push(&repo.commit("nothing changed")),
        json!({ "weekly": true }),
    );
    assert!(!again.ran("arm") && !again.ran("build"), "{again}");

    repo.write("src/arm.sh", "echo arm changed\n");
    let changed = run(
        &mut sim,
        &push(&repo.commit("Change arm")),
        json!({ "weekly": true }),
    );
    assert!(changed.ran("arm"), "{changed}");
}

/// A flag set both by the subject and by its parameter is logged under both.
#[test]
fn a_flag_set_both_ways_is_logged_under_both() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let report = run(
        &mut sim,
        &push(&repo.commit("Again [run all]")),
        json!({ "run_all_jobs": true }),
    );
    let log: String = report
        .job("setup")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect();
    assert!(
        log.contains("the pipeline's parameters set run_all\n"),
        "{report}"
    );
    assert!(log.contains("the commit sets run_all\n"), "{report}");
}
