//! Commit flags on CircleCI when they can't be honoured, end to end in mockci. A job waiting for
//! a flag runs only when `cigen flags` read the subject and found the flag: when it fails, or the
//! plan fails after a flag switched jobs on, the setup job continues with the config without the
//! gated jobs (`.circleci/ungated.yml`), so the others run, and then fails, saying why.
//!
//! Each failure is made with an exported bash function named `cigen`, which every step's bash
//! runs in place of the binary: the install step puts the real one first on `PATH`, so a script
//! on `PATH` couldn't stand in for it.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci
flags:
  extra: { subject: '[extra]' }
workflows:
  ci:
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Build, command: echo build }
      extra_tests:
        image: cimg/base:current
        run_if_flag: extra
        inputs: ['src/**']
        steps:
          - run: { name: Extra tests, command: echo extra }
";

/// A pipeline whose `cigen <command>` fails.
fn failing(command: &str, subject: &str) -> PipelineReport {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/main.sh", "echo main\n")
        .generate();
    let sha = repo.commit(subject);
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env(
        "BASH_FUNC_cigen%%",
        &format!(
            "() {{ if [ \"$1\" = {command} ]; then echo \"cigen {command} broke\" >&2; return 1; fi; command cigen \"$@\"; }}"
        ),
    );
    sim.run_circleci(&Event::Push {
        branch: "main".into(),
        sha,
    })
    .expect("run the pipeline")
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
fn unread_flags_run_no_gated_job_and_fail_the_setup_job() {
    for subject in ["A plain commit", "Check more [extra]"] {
        let report = failing("flags", subject);
        assert!(report.ran("build"), "{subject}: {report}");
        assert!(!report.ran("extra_tests"), "{subject}: {report}");
        assert_eq!(
            report.job("cigen_gate").result,
            Outcome::Success,
            "{subject}: {report}"
        );
        assert_eq!(
            report.job("setup").result,
            Outcome::Failure,
            "{subject}: {report}"
        );
        assert!(
            setup_log(&report).contains("The commit's flags couldn't be read"),
            "{subject}: {report}"
        );
    }
}

/// The plan fails after the subject switched `extra_tests` on: it doesn't run, and the setup job
/// fails so the pipeline doesn't pass as if it had.
#[test]
fn a_failed_plan_after_a_flag_runs_no_gated_job_and_fails_the_setup_job() {
    let report = failing("plan", "Check more [extra]");
    assert!(report.ran("build"), "{report}");
    assert!(!report.ran("extra_tests"), "{report}");
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    assert!(
        setup_log(&report).contains("the jobs waiting for the flags this commit set didn't run"),
        "{report}"
    );
}

/// Without a flag set, a failed plan loses nothing the commit asked for: every job without a
/// flag runs, and the setup job passes.
#[test]
fn a_failed_plan_without_a_flag_still_passes() {
    let report = failing("plan", "A plain commit");
    assert!(report.ran("build"), "{report}");
    assert!(!report.ran("extra_tests"), "{report}");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert!(
        setup_log(&report).contains("WARNING: cigen plan failed"),
        "{report}"
    );
}
