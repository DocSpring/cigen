//! Commit flags on CircleCI, end to end in mockci: the setup job reads the commit's subject with
//! `cigen flags`, leaves out the jobs waiting for a flag that isn't set, and runs every job for a
//! flag with `effect: rerun`. A flag only ever makes more run.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci
flags:
  run_all: { subject: '[run all]', effect: rerun }
  extra: { subject: '[extra]' }
workflows:
  ci:
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Build, command: sh src/build.sh }
      extra_tests:
        image: cimg/base:current
        run_if_flag: extra
        inputs: ['src/**']
        steps:
          - run: { name: Extra tests, command: sh src/extra.sh }
";

fn fixture(extra_script: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/build.sh", "echo build\n")
        .write("src/extra.sh", extra_script)
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    sim
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

fn pipeline(sim: &mut Simulator, event: &Event) -> PipelineReport {
    let report = sim.run_circleci(event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    report
}

fn gate(report: &PipelineReport) -> Outcome {
    report.job("cigen_gate").result
}

fn setup_log(report: &PipelineReport) -> String {
    report
        .job("setup")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect()
}

#[test]
fn without_the_flag_the_gated_job_is_left_out_and_the_gate_passes() {
    let repo = fixture("exit 1\n");
    let mut sim = simulator(&repo);
    let report = pipeline(&mut sim, &push(&repo.commit("Fix a typo")));
    assert!(report.ran("build"), "{report}");
    assert!(!report.ran("extra_tests"), "{report}");
    assert_eq!(gate(&report), Outcome::Success, "{report}");
    assert!(
        setup_log(&report).contains("leaving out extra_tests"),
        "{report}"
    );
}

#[test]
fn with_the_flag_a_failing_gated_job_fails_the_gate() {
    let repo = fixture("exit 1\n");
    let mut sim = simulator(&repo);
    let report = pipeline(&mut sim, &push(&repo.commit("Check more [extra]")));
    assert!(report.ran("extra_tests"), "{report}");
    assert_eq!(
        report.job("extra_tests").result,
        Outcome::Failure,
        "{report}"
    );
    assert_ne!(gate(&report), Outcome::Success, "{report}");
}

/// The subject is only searched for each flag's literal text: shell and expression syntax in it
/// is never evaluated, and a flag in the message's body doesn't count.
#[test]
fn a_hostile_subject_is_never_evaluated() {
    let repo = fixture("echo extra\n");
    let marker = repo.path().join("evaluated");
    let marker = marker.display();
    let subject = format!(
        "$(touch {marker}) `touch {marker}` ${{{{ github.token }}}} << pipeline.id >> \"q' \\$HOME [extra]"
    );
    let mut sim = simulator(&repo);
    let report = pipeline(
        &mut sim,
        &push(&repo.commit(&format!("{subject}\n\nbody [run all]\n"))),
    );
    assert!(report.ran("extra_tests"), "{report}");
    assert!(
        setup_log(&report).contains("the commit sets extra\n"),
        "the body's [run all] doesn't count\n{report}"
    );
    assert!(!repo.path().join("evaluated").exists(), "{report}");
}

/// `effect: rerun` runs every job and still records their passes, so the next commit with the
/// same inputs skips.
#[test]
fn a_rerun_flag_runs_every_job_and_still_records() {
    let repo = fixture("echo extra\n");
    let mut sim = simulator(&repo);
    assert!(pipeline(&mut sim, &push(&repo.commit("initial"))).ran("build"));
    let same = pipeline(&mut sim, &push(&repo.commit("nothing changed")));
    assert!(!same.ran("build"), "{same}");

    let rerun = pipeline(&mut sim, &push(&repo.commit("Again [run all]")));
    assert!(rerun.ran("build"), "{rerun}");
    assert!(
        !rerun.ran("extra_tests"),
        "a rerun runs what the commit's flags include\n{rerun}"
    );
    assert_eq!(gate(&rerun), Outcome::Success, "{rerun}");

    let after = pipeline(&mut sim, &push(&repo.commit("plain again")));
    assert!(!after.ran("build"), "the rerun recorded its pass\n{after}");

    // Its pass is for those inputs only: a change runs the job again.
    repo.write("src/build.sh", "echo build changed\n");
    let changed = pipeline(&mut sim, &push(&repo.commit("Change the build")));
    assert!(changed.ran("build"), "{changed}");
}

/// A pull request from a fork ignores a flag without `forks: true`: its author can't make the
/// pipeline run more than its defaults.
#[test]
fn a_fork_pull_request_ignores_the_flags() {
    let repo = fixture("echo extra\n");
    repo.commit("initial");
    repo.switch("feature", true);
    let sha = repo.commit("From a fork [extra] [run all]");
    let mut sim = simulator(&repo);
    sim.fork_pull_requests(true);
    let report = pipeline(
        &mut sim,
        &Event::PullRequest {
            number: 7,
            head: "feature".into(),
            base: "main".into(),
            sha,
        },
    );
    assert!(!report.ran("extra_tests"), "{report}");
    assert!(
        setup_log(&report).contains("ignoring extra, run_all on a pull request from a fork"),
        "{report}"
    );
}

/// A scheduled pipeline runs every job that isn't waiting for a flag, passes recorded or not,
/// and ignores the commit's flags: the gated job stays out even when the subject sets its flag.
#[test]
fn a_scheduled_pipeline_runs_every_ungated_job_and_ignores_flags() {
    let repo = fixture("exit 1\n");
    let mut sim = simulator(&repo);
    sim.circleci_integration(CircleciIntegration::GithubApp);
    let sha = repo.commit("Check more [extra]");
    let first = pipeline(&mut sim, &push(&sha));
    assert!(first.ran("build") && first.ran("extra_tests"), "{first}");

    let report = pipeline(
        &mut sim,
        &Event::OnBranch {
            name: "schedule".into(),
            branch: "main".into(),
            sha,
        },
    );
    assert!(
        report.ran("build"),
        "a schedule runs a job that passed: {report}"
    );
    assert!(!report.ran("extra_tests"), "{report}");
    assert_eq!(gate(&report), Outcome::Success, "{report}");
    assert!(
        setup_log(&report).contains("commit flags are ignored"),
        "{report}"
    );
}
