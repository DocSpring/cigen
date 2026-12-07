//! `triggers: { schedules }` on CircleCI (#36): a scheduled pipeline runs the workflows whose
//! triggers name its schedule, and no workflow whose triggers leave schedules out. A workflow
//! without `triggers:` runs on every pipeline, as before. The setup job tells a schedule apart by
//! `circleci: { scheduled_pipeline_signal }`: `pipeline.schedule.name` matches each schedule by
//! name, `pipeline.trigger.type` only says the pipeline is scheduled (so every workflow with
//! schedules must name the same ones), and `none` can't tell, so schedules are an error there.

mod support;

use cigen_mockci::{CircleciIntegration, Event, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::validate::validate;

fn job(name: &str) -> String {
    format!(
        "    jobs:\n      {name}:\n        image: cimg/base:current\n        inputs: ['src/**']\n        \
         steps:\n          - run:\n              name: Run\n              command: sh src/run.sh\n"
    )
}

/// `ci` on pushes to main; a workflow per `(name, schedules)`, each with its own job; and
/// `always`, without `triggers:`.
fn config(signal: &str, scheduled: &[(&str, &[&str])]) -> String {
    let mut text = format!(
        "provider: circleci\ncircleci:\n  scheduled_pipeline_signal: {signal}\nworkflows:\n  ci:\n    \
         triggers:\n      pushes: [main]\n{}  always:\n{}",
        job("build"),
        job("lint")
    );
    for (workflow, names) in scheduled {
        text.push_str(&format!("  {workflow}:\n    triggers:\n      schedules:\n"));
        for name in *names {
            text.push_str(&format!(
                "        - {{ name: {name}, cron: '0 3 * * *' }}\n"
            ));
        }
        text.push_str(&job(&format!("{workflow}_job")));
    }
    text
}

fn fixture(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/run.sh", "echo running\n")
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo, integration: CircleciIntegration) -> Simulator {
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .circleci_integration(integration);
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

/// The workflows the pipeline ran, by name.
fn ran(report: &PipelineReport) -> Vec<String> {
    let mut names: Vec<String> = report
        .workflows
        .keys()
        .filter(|name| name.as_str() != "setup")
        .cloned()
        .collect();
    names.sort();
    names
}

#[test]
fn a_scheduled_pipeline_runs_only_the_workflows_with_schedules() {
    let repo = fixture(&config(
        "pipeline.trigger.type",
        &[("nightly", &["nightly"]), ("also", &["nightly"])],
    ));
    let mut sim = simulator(&repo, CircleciIntegration::GithubApp);
    let sha = repo.commit("initial");
    assert_eq!(
        ran(&sim.run_circleci(&push(&sha)).unwrap()),
        ["always", "ci"]
    );
    for _ in 0..2 {
        let report = sim.run_circleci(&schedule(&sha)).unwrap();
        assert_eq!(ran(&report), ["also", "always", "nightly"], "{report}");
        assert!(
            report.ran("nightly_job"),
            "a scheduled pipeline never skips\n{report}"
        );
    }
}

#[test]
fn the_schedule_name_signal_runs_the_workflows_that_name_the_schedule() {
    let repo = fixture(&config(
        "pipeline.schedule.name",
        &[
            ("nightly", &["nightly"]),
            ("weekly", &["weekly", "monthly"]),
        ],
    ));
    let mut sim = simulator(&repo, CircleciIntegration::Server);
    let sha = repo.commit("initial");
    assert_eq!(
        ran(&sim.run_circleci(&push(&sha)).unwrap()),
        ["always", "ci"]
    );
    for (name, expected) in [
        ("nightly", &["always", "nightly"][..]),
        ("weekly", &["always", "weekly"]),
        ("monthly", &["always", "weekly"]),
        ("another", &["always"]),
    ] {
        sim.circleci_schedule_name(name);
        let report = sim.run_circleci(&schedule(&sha)).unwrap();
        assert_eq!(ran(&report), expected, "{name}\n{report}");
    }
}

#[test]
fn schedules_the_signal_cant_tell_apart_are_errors() {
    for (text, says) in [
        (
            config("none", &[("nightly", &["nightly"])]),
            "`scheduled_pipeline_signal: none`",
        ),
        (
            config(
                "pipeline.trigger.type",
                &[("nightly", &["nightly"]), ("weekly", &["weekly"])],
            ),
            "`pipeline.trigger.type`",
        ),
        (
            config("pipeline.schedule_name", &[("nightly", &["nightly"])]),
            "`scheduled_pipeline_signal: pipeline.schedule_name` isn't a value cigen knows",
        ),
        (
            config(
                "pipeline.schedule.name",
                &[("nightly", &["'x << pipeline.id >>'"])],
            ),
            "has `<<`, `>>` or a quote",
        ),
        (
            config("pipeline.schedule.name", &[("nightly", &["\"it's\""])]),
            "has `<<`, `>>` or a quote",
        ),
    ] {
        let (valid, errors) = validate(&text);
        assert!(!valid, "{text}");
        assert!(
            errors
                .iter()
                .any(|(code, _, message)| code == "invalid_triggers" && message.contains(says)),
            "{errors:?}"
        );
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", &text)
            .write("src/run.sh", "echo running\n");
        let error = repo.try_generate().unwrap_err();
        assert!(error.contains(says), "{error}");
    }
}
