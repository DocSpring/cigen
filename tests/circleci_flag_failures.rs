//! Commit flags on CircleCI when they can't be honoured, end to end in mockci. A job waiting for
//! a flag runs only when `cigen flags` read the subject and found the flag. When it fails, or the
//! plan fails after a flag switched jobs on, or the flags' job lists go missing, the setup job
//! continues with the config without the gated jobs (`.circleci/ungated.yml`), so the others
//! run, and then both it and `cigen_gate` fail, saying why.
//!
//! Each failure is made with an exported bash function named `cigen`, which every step's bash
//! runs in place of the binary: the install step puts the real one first on `PATH`, so a script
//! on `PATH` couldn't stand in for it.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci
flags:
  extra: { subject: '[extra]', parameter: extra_tests }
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

/// `cigen <command>` fails.
fn breaks(command: &str) -> String {
    format!(
        "if [ \"$1\" = {command} ]; then echo \"cigen {command} broke\" >&2; return 1; fi; command cigen \"$@\""
    )
}

/// Runs `cigen` as itself, then `after` (shell, run whatever it returned).
fn then(after: &str) -> String {
    format!("command cigen \"$@\"; rc=$?; {after}; return $rc")
}

/// A pipeline for `event` where every `cigen` call runs `shim` (a bash function's body).
fn pipeline(shim: &str, event: impl FnOnce(&FixtureRepo) -> Event) -> PipelineReport {
    pipeline_with(shim, event, serde_json::Map::new())
}

/// [`pipeline`], started with the pipeline `parameters` given.
fn pipeline_with(
    shim: &str,
    event: impl FnOnce(&FixtureRepo) -> Event,
    parameters: serde_json::Map<String, serde_json::Value>,
) -> PipelineReport {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/main.sh", "echo main\n")
        .generate();
    let event = event(&repo);
    // Every stand-in, the registry's included: a live lookup of `cimg/base:current` could
    // time out under load, or the tag move, between two pipelines (#459).
    let mut sim = support::skip::simulator(&repo);
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim.runner_env("BASH_FUNC_cigen%%", &format!("() {{ {shim}; }}"));
    sim.run_circleci_with(&event, parameters)
        .expect("run the pipeline")
}

fn push(subject: &str) -> impl FnOnce(&FixtureRepo) -> Event + '_ {
    move |repo| Event::Push {
        branch: "main".into(),
        sha: repo.commit(subject),
    }
}

fn setup_log(report: &PipelineReport) -> String {
    report
        .job("setup")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect()
}

/// The setup job and the gate both failed, the gated job didn't run, and `build` did.
fn unhonoured(report: &PipelineReport, why: &str) {
    assert!(report.ran("build"), "{report}");
    assert!(!report.ran("extra_tests"), "{report}");
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
    assert!(setup_log(report).contains(why), "{report}");
}

#[test]
fn unread_flags_run_no_gated_job_and_fail_the_setup_job_and_the_gate() {
    for subject in ["A plain commit", "Check more [extra]"] {
        let report = pipeline(&breaks("flags"), push(subject));
        unhonoured(&report, "The commit's flags couldn't be read");
    }
}

/// The plan fails after the subject switched `extra_tests` on: it doesn't run, and the pipeline
/// doesn't pass as if it had.
#[test]
fn a_failed_plan_after_a_flag_runs_no_gated_job_and_fails() {
    let report = pipeline(&breaks("plan"), push("Check more [extra]"));
    unhonoured(
        &report,
        "cigen plan failed (it says why above), so these jobs didn't run: extra_tests",
    );
}

/// Without a flag set, a failed plan loses nothing the commit asked for: every job without a
/// flag runs, and the setup job and the gate pass.
#[test]
fn a_failed_plan_without_a_flag_still_passes() {
    let report = pipeline(&breaks("plan"), push("A plain commit"));
    assert!(
        report.ran("build") && !report.ran("extra_tests"),
        "{report}"
    );
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    assert!(
        setup_log(&report).contains("WARNING: cigen plan failed"),
        "{report}"
    );
}

/// A scheduled pipeline ignores the commit's flags, so a failed plan there loses nothing, even
/// on a commit whose subject sets one.
#[test]
fn a_failed_plan_on_a_schedule_isnt_lost() {
    let report = pipeline(&breaks("plan"), |repo| Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
        sha: repo.commit("Check more [extra]"),
    });
    assert!(
        report.ran("build") && !report.ran("extra_tests"),
        "{report}"
    );
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
}

/// A scheduled pipeline ignores the commit's flags, so failing to read them loses nothing: the
/// jobs without a flag run, the gated one doesn't, and the setup job and the gate pass.
#[test]
fn unread_flags_on_a_schedule_lose_nothing() {
    let report = pipeline(&breaks("flags"), |repo| Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
        sha: repo.commit("Check more [extra]"),
    });
    assert!(
        report.ran("build") && !report.ran("extra_tests"),
        "{report}"
    );
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
}

/// `cigen flags` lists the gated jobs itself, so the plan doesn't depend on `ungated.yml`
/// being committed: without it, a plain commit still leaves the gated job out and a flagged one
/// runs it.
#[test]
fn a_missing_ungated_yml_still_leaves_the_gated_job_out() {
    let missing = then("rm -f .circleci/ungated.yml");
    let plain = pipeline(&missing, push("A plain commit"));
    assert!(plain.ran("build") && !plain.ran("extra_tests"), "{plain}");
    assert_eq!(plain.job("cigen_gate").result, Outcome::Success, "{plain}");
    let flagged = pipeline(&missing, push("Check more [extra]"));
    assert!(flagged.ran("extra_tests"), "{flagged}");
}

/// With `ungated.yml` missing and the plan failing, there's nothing safe to continue with: the
/// setup job fails before continuing, so no job runs.
#[test]
fn a_missing_ungated_yml_and_a_failed_plan_stop_the_pipeline() {
    let shim = format!("rm -f .circleci/ungated.yml; {}", breaks("plan"));
    let report = pipeline(&shim, push("A plain commit"));
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    assert!(
        !report.ran("build") && !report.ran("extra_tests"),
        "{report}"
    );
    assert!(
        setup_log(&report).contains("ungated.yml is missing"),
        "{report}"
    );
}

/// The flags' `off` list disappears between reading the flags and planning: the plan refuses
/// the directory, and the pipeline runs without the gated job and fails.
#[test]
fn a_missing_off_list_runs_no_gated_job_and_fails() {
    let shim =
        then("if [ \"$1\" = flags ]; then rm -f \"${MOCKCI_TMP:-/tmp}/cigen/flags/off\"; fi");
    let report = pipeline(&shim, push("Check more [extra]"));
    unhonoured(&report, "job lists are missing");
}

/// A flag set by the pipeline's parameter, not the commit's subject, switches the gated job on
/// just the same: when the plan then fails, the job doesn't run and the pipeline doesn't pass as
/// if it had, on a push and on a schedule alike.
#[test]
fn a_failed_plan_after_a_parameter_set_a_flag_runs_no_gated_job_and_fails() {
    let mut on = serde_json::Map::new();
    on.insert("extra_tests".into(), serde_json::Value::Bool(true));
    let pushed = pipeline_with(&breaks("plan"), push("A plain commit"), on.clone());
    unhonoured(
        &pushed,
        "cigen plan failed (it says why above), so these jobs didn't run: extra_tests",
    );
    let scheduled = pipeline_with(
        &breaks("plan"),
        |repo| Event::OnBranch {
            name: "schedule".into(),
            branch: "main".into(),
            sha: repo.commit("A plain commit"),
        },
        on,
    );
    unhonoured(
        &scheduled,
        "cigen plan failed (it says why above), so these jobs didn't run: extra_tests",
    );
}
