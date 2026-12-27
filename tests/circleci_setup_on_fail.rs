//! `circleci: { setup_options: { on_fail } }` (#1073): `run` steps the setup job runs when one of
//! its steps failed. Nobody watches a scheduled pipeline as it runs, so a nightly whose setup job
//! fails can report it. With `scheduled_only`, a failed push pipeline's setup job runs them but
//! they stop at once; a setup job that passes never runs them.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport, Simulator};
use support::circleci::log;
use support::fixture_repo::FixtureRepo;

const ALERT: &str = "setup failed alert";

fn config(on_fail: &str) -> String {
    format!(
        "provider: circleci\ncircleci:\n  setup_options:\n{on_fail}\
         workflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        \
         inputs: ['src/**']\n        steps:\n          - run: {{ name: Build, command: sh src/build.sh }}\n"
    )
}

fn on_fail(scheduled_only: bool) -> String {
    format!(
        "    on_fail:\n      scheduled_only: {scheduled_only}\n      steps:\n        \
         - run: {{ name: Report the failure, command: 'echo \"{ALERT}\"' }}\n"
    )
}

/// The project at `text`, generated and committed.
fn fixture(text: &str) -> (FixtureRepo, String) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", text)
        .write("src/build.sh", "echo build\n")
        .generate();
    let sha = repo.commit("initial");
    (repo, sha)
}

/// Runs the pipeline. With `fail`, the setup job's cigen download finds no release, as a
/// download error in a real nightly would.
fn run(repo: &FixtureRepo, event: &Event, fail: bool) -> PipelineReport {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    let release = if fail {
        format!("file://{}", repo.path().join("no-release-here").display())
    } else {
        support::release::release_url()
    };
    sim.runner_env("CIGEN_RELEASE_URL", &release);
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim.run_circleci(event).expect("run the pipeline")
}

fn schedule(sha: &str) -> Event {
    Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
        sha: sha.into(),
    }
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

/// Whether the setup job ran the alert's command, which prints the alert.
fn alerted(report: &PipelineReport) -> bool {
    log(report, "setup").contains(ALERT)
}

#[test]
fn a_failing_scheduled_setup_job_runs_the_steps() {
    let (repo, sha) = fixture(&config(&on_fail(true)));
    let report = run(&repo, &schedule(&sha), true);
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    assert!(alerted(&report), "{report}");
}

#[test]
fn a_failing_push_pipeline_skips_scheduled_only_steps() {
    let (repo, sha) = fixture(&config(&on_fail(true)));
    let report = run(&repo, &push(&sha), true);
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    assert!(!alerted(&report), "{report}");
    assert!(
        log(&report, "setup").contains("Not a scheduled pipeline"),
        "{report}"
    );
}

#[test]
fn without_scheduled_only_a_failing_push_pipeline_runs_them() {
    let (repo, sha) = fixture(&config(&on_fail(false)));
    let report = run(&repo, &push(&sha), true);
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    assert!(alerted(&report), "{report}");
}

#[test]
fn a_passing_setup_job_never_runs_them() {
    let (repo, sha) = fixture(&config(&on_fail(false)));
    let report = run(&repo, &schedule(&sha), false);
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert!(!alerted(&report), "{report}");
    assert!(report.ran("build"), "{report}");
}

fn generate_error(text: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", text)
        .write("src/build.sh", "echo build\n");
    let output = support::cigen()
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn it_takes_only_run_steps_without_when() {
    let checkout = "    on_fail:\n      steps:\n        - checkout\n";
    let error = generate_error(&config(checkout));
    assert!(error.contains("takes only `run` steps"), "{error}");
    let when = "    on_fail:\n      steps:\n        - run: { command: echo hi, when: always }\n";
    let error = generate_error(&config(when));
    assert!(error.contains("sets `when`"), "{error}");
}

#[test]
fn scheduled_only_needs_a_scheduled_signal() {
    let text = config(&on_fail(true)).replacen(
        "circleci:\n",
        "circleci:\n  scheduled_pipeline_signal: none\n",
        1,
    );
    let error = generate_error(&text);
    assert!(
        error.contains("needs a way to tell a scheduled pipeline apart"),
        "{error}"
    );
}

#[test]
fn a_project_without_circleci_refuses_it() {
    let text = config(&on_fail(false)).replacen("provider: circleci", "provider: github", 1);
    let error = generate_error(&text);
    assert!(error.contains("doesn't generate for CircleCI"), "{error}");
}
