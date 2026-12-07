//! mockci's CircleCI pipeline values that say what started a pipeline: `pipeline.trigger.type`,
//! `pipeline.event.name` and `pipeline.schedule.name`. Which of them a pipeline defines depends
//! on the project's integration, and CircleCI refuses a config that names one it doesn't.

use crate::support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, Simulator};
use support::circleci::{log, push_to, repo_with};

/// One job that prints each value named in `names`.
fn config(names: &[&str]) -> String {
    let command: Vec<String> = names
        .iter()
        .map(|name| format!("echo \"{name}=[<< {name} >>]\""))
        .collect();
    format!(
        "version: 2.1\njobs:\n  show:\n    docker: [{{ image: cimg/base:current }}]\n    steps:\n      - run: |\n          {}\nworkflows:\n  ci:\n    jobs: [show]\n",
        command.join("\n          ")
    )
}

fn schedule(sha: &str) -> Event {
    Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
        sha: sha.into(),
    }
}

const CLOUD: [&str; 2] = ["pipeline.trigger.type", "pipeline.event.name"];
const ALL: [&str; 3] = [
    "pipeline.trigger.type",
    "pipeline.event.name",
    "pipeline.schedule.name",
];

fn shown(sim: &mut Simulator, event: &Event) -> String {
    let report = sim.run_circleci(event).expect("run the pipeline");
    assert_eq!(report.job("show").result, Outcome::Success, "{report}");
    log(&report, "show")
}

#[test]
fn a_github_app_pipeline_says_whether_a_schedule_started_it() {
    let (repo, sha) = repo_with(&config(&CLOUD));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let pushed = shown(&mut sim, &push_to("main", &sha));
    assert!(
        pushed.contains("pipeline.trigger.type=[github_app]")
            && pushed.contains("pipeline.event.name=[push]"),
        "{pushed}"
    );
    let scheduled = shown(&mut sim, &schedule(&sha));
    assert!(
        scheduled.contains("pipeline.trigger.type=[schedule]")
            && scheduled.contains("pipeline.event.name=[schedule]"),
        "{scheduled}"
    );
}

#[test]
fn a_github_app_pipeline_has_no_schedule_name_and_refuses_a_config_naming_it() {
    let (repo, sha) = repo_with(&config(&["pipeline.schedule.name"]));
    let mut sim = Simulator::new(repo.path()).unwrap();
    for event in [push_to("main", &sha), schedule(&sha)] {
        let error = sim.run_circleci(&event).unwrap_err();
        assert!(
            format!("{error:#}").contains("Unknown variable(s): pipeline.schedule.name"),
            "{error:#}"
        );
    }
}

#[test]
fn an_oauth_pipeline_defines_all_three_and_names_its_schedule() {
    let (repo, sha) = repo_with(&config(&ALL));
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.circleci_integration(CircleciIntegration::GithubOauth);
    let pushed = shown(&mut sim, &push_to("main", &sha));
    assert!(
        pushed.contains("pipeline.event.name=[push]")
            && pushed.contains("pipeline.schedule.name=[]")
            && !pushed.contains("pipeline.trigger.type=[schedule]"),
        "{pushed}"
    );
    let scheduled = shown(&mut sim, &schedule(&sha));
    assert!(
        scheduled.contains("pipeline.trigger.type=[schedule]")
            && scheduled.contains("pipeline.event.name=[schedule]")
            && scheduled.contains("pipeline.schedule.name=[mockci schedule]"),
        "{scheduled}"
    );
}

#[test]
fn a_server_pipeline_has_only_the_schedule_name() {
    let (repo, sha) = repo_with(&config(&["pipeline.schedule.name"]));
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.circleci_integration(CircleciIntegration::Server);
    assert!(shown(&mut sim, &push_to("main", &sha)).contains("pipeline.schedule.name=[]"));
    assert!(shown(&mut sim, &schedule(&sha)).contains("pipeline.schedule.name=[mockci schedule]"));

    let (repo, sha) = repo_with(&config(&["pipeline.trigger.type"]));
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.circleci_integration(CircleciIntegration::Server);
    let error = sim.run_circleci(&push_to("main", &sha)).unwrap_err();
    assert!(
        format!("{error:#}").contains("Unknown variable(s): pipeline.trigger.type"),
        "{error:#}"
    );
}

/// The refusal is CircleCI's compile step: a job that would never run still can't name one.
#[test]
fn an_undefined_value_in_a_job_no_workflow_runs_is_still_refused() {
    let text = config(&[]).replace(
        "workflows:",
        "  unused:\n    docker: [{ image: cimg/base:current }]\n    steps:\n      - run: echo << pipeline.schedule.name >>\nworkflows:",
    );
    let (repo, sha) = repo_with(&text);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let error = sim.run_circleci(&push_to("main", &sha)).unwrap_err();
    assert!(
        format!("{error:#}").contains("Unknown variable(s): pipeline.schedule.name"),
        "{error:#}"
    );
}

#[test]
fn other_github_triggers_are_still_refused() {
    let (repo, sha) = repo_with(&config(&CLOUD));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let error = sim
        .run_circleci(&Event::OnBranch {
            name: "workflow_dispatch".into(),
            branch: "main".into(),
            sha,
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("GitHub trigger"), "{error:#}");
}

#[test]
fn a_pull_request_is_its_own_event_on_the_github_app_and_a_push_on_oauth() {
    let (repo, sha) = repo_with(&config(&CLOUD));
    let pull_request = Event::PullRequest {
        number: 7,
        head: "feature".into(),
        base: "main".into(),
        sha: sha.clone(),
    };
    let mut sim = Simulator::new(repo.path()).unwrap();
    let app = shown(&mut sim, &pull_request);
    assert!(
        app.contains("pipeline.trigger.type=[github_app]")
            && app.contains("pipeline.event.name=[pull_request]"),
        "{app}"
    );
    sim.circleci_integration(CircleciIntegration::GithubOauth);
    let oauth = shown(&mut sim, &pull_request);
    assert!(oauth.contains("pipeline.event.name=[push]"), "{oauth}");
}
