//! A CircleCI scheduled pipeline never skips: the setup job continues with
//! every job, as `skip_cache` does, and their passes record as usual for the pushes after it.
//! The setup job tells a schedule apart by one pipeline value, chosen by
//! `circleci: { scheduled_pipeline_signal: ... }`; CircleCI refuses a config naming a value its
//! pipeline doesn't define, so the wrong choice fails loudly rather than skipping. `none`, for
//! GitLab, which defines neither, reads no value, and its schedules skip as before.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const TEST: &str = "image: cimg/base:current\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n";

fn fixture(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write(".cigen/workflows/ci/jobs/test.yml", TEST)
        .write("src/test.sh", "echo testing\n")
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo, integration: CircleciIntegration) -> Simulator {
    // Every stand-in, the registry's included: a live lookup of `cimg/base:current` could
    // time out under load, or the tag move, between two pipelines (#459).
    let mut sim = support::skip::simulator(repo);
    sim.circleci_integration(integration);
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

/// Runs the pipeline, checks the setup job and the gate passed, and says whether `test` ran.
fn test_ran(sim: &mut Simulator, event: &Event) -> bool {
    let report: PipelineReport = sim.run_circleci(event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report.ran("test")
}

/// The scenario every signal must pass: a schedule runs a job that passed, its pass records,
/// and pushes skip on it.
fn a_schedule_runs_and_records(repo: &FixtureRepo, sim: &mut Simulator) {
    let sha = repo.commit("initial");
    assert!(test_ran(sim, &push(&sha)));
    assert!(
        !test_ran(sim, &push(&sha)),
        "a push of the same commit skips"
    );
    assert!(
        test_ran(sim, &schedule(&sha)),
        "a scheduled pipeline must run the job"
    );
    let report = sim.run_circleci(&push(&sha)).expect("run the pipeline");
    assert!(
        !report.ran("test"),
        "pushes still skip afterwards: {report}"
    );

    // A scheduled pipeline that misses records its pass for the pushes after it.
    repo.write("src/test.sh", "echo testing again\n");
    let changed = repo.commit("change the test");
    assert!(test_ran(sim, &schedule(&changed)));
    assert!(
        !test_ran(sim, &push(&changed)),
        "a push skips on the scheduled pipeline's pass"
    );
}

#[test]
fn by_default_a_scheduled_pipeline_runs_every_job_and_records_its_passes() {
    let repo = fixture("provider: circleci\n");
    let mut sim = simulator(&repo, CircleciIntegration::GithubApp);
    a_schedule_runs_and_records(&repo, &mut sim);
}

#[test]
fn the_default_signal_works_on_an_oauth_project_too() {
    let repo = fixture("provider: circleci\n");
    let mut sim = simulator(&repo, CircleciIntegration::GithubOauth);
    a_schedule_runs_and_records(&repo, &mut sim);
}

#[test]
fn the_schedule_name_signal_works_on_server() {
    let repo = fixture(
        "provider: circleci\ncircleci:\n  scheduled_pipeline_signal: pipeline.schedule.name\n",
    );
    let mut sim = simulator(&repo, CircleciIntegration::Server);
    a_schedule_runs_and_records(&repo, &mut sim);
}

#[test]
fn a_schedule_name_with_quotes_and_a_command_still_runs_every_job_and_runs_nothing() {
    let repo = fixture(
        "provider: circleci\ncircleci:\n  scheduled_pipeline_signal: pipeline.schedule.name\n",
    );
    let mut sim = simulator(&repo, CircleciIntegration::Server);
    sim.circleci_schedule_name(r#"run "full suite" $(echo INJECTED >&2) 'nightly' \ $HOME"#);
    let sha = repo.commit("initial");
    assert!(test_ran(&mut sim, &push(&sha)));
    let report = sim.run_circleci(&schedule(&sha)).expect("run the pipeline");
    assert!(
        report.ran("test"),
        "a scheduled pipeline must run the job: {report}"
    );
    let setup: String = report
        .job("setup")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect();
    assert!(
        !setup.contains("INJECTED"),
        "the schedule's name ran as a command: {setup}"
    );
}

#[test]
fn a_signal_the_pipeline_lacks_fails_loudly() {
    let repo = fixture("provider: circleci\n");
    let mut sim = simulator(&repo, CircleciIntegration::Server);
    let sha = repo.commit("initial");
    let error = sim.run_circleci(&push(&sha)).unwrap_err();
    assert!(
        format!("{error:#}").contains("Unknown variable(s): pipeline.trigger.type"),
        "{error:#}"
    );

    let repo = fixture(
        "provider: circleci\ncircleci:\n  scheduled_pipeline_signal: pipeline.schedule.name\n",
    );
    let mut sim = simulator(&repo, CircleciIntegration::GithubApp);
    let sha = repo.commit("initial");
    let error = sim.run_circleci(&push(&sha)).unwrap_err();
    assert!(
        format!("{error:#}").contains("Unknown variable(s): pipeline.schedule.name"),
        "{error:#}"
    );
}

#[test]
fn with_no_signal_a_gitlab_project_compiles_and_its_schedules_skip_as_before() {
    let repo = fixture("provider: circleci\ncircleci:\n  scheduled_pipeline_signal: none\n");
    let setup = std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap();
    assert!(
        !setup.contains("pipeline.trigger.type") && !setup.contains("pipeline.schedule.name"),
        "{setup}"
    );
    let mut sim = simulator(&repo, CircleciIntegration::Gitlab);
    let sha = repo.commit("initial");
    assert!(test_ran(&mut sim, &push(&sha)));
    assert!(
        !test_ran(&mut sim, &schedule(&sha)),
        "with no signal, a scheduled pipeline skips like a push"
    );
}

#[test]
fn neither_signal_compiles_on_gitlab() {
    for config in [
        "provider: circleci\n",
        "provider: circleci\ncircleci:\n  scheduled_pipeline_signal: pipeline.schedule.name\n",
    ] {
        let repo = fixture(config);
        let mut sim = simulator(&repo, CircleciIntegration::Gitlab);
        let sha = repo.commit("initial");
        let error = sim.run_circleci(&push(&sha)).unwrap_err();
        assert!(
            format!("{error:#}").contains("Unknown variable(s)"),
            "{error:#}"
        );
    }
}

#[test]
fn an_unknown_signal_is_an_error_that_lists_the_choices() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  scheduled_pipeline_signal: pipeline.trigger_source\n",
    )
    .write(".cigen/workflows/ci/jobs/test.yml", TEST)
    .write("src/test.sh", "echo testing\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("scheduled_pipeline_signal")
            && stderr.contains("pipeline.trigger.type")
            && stderr.contains("pipeline.schedule.name")
            && stderr.contains("`none`"),
        "{stderr}"
    );
}
