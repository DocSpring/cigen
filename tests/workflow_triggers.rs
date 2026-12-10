//! A workflow's provider-neutral `triggers:` (#36): pushes and tags by GitHub's filter patterns,
//! pull requests, named schedules and manual runs, rendered as GitHub's `on:` and run in mockci.
//! Triggers decide which events start a run, never what a run skips: a changed input still
//! runs its job, a scheduled run still runs every job, and a manual run with `cigen_force`
//! does too.

mod support;

use cigen_mockci::Event;
use serde_yaml::Value;
use std::collections::BTreeMap;
use support::fixture_repo::FixtureRepo;
use support::planner::{PLANNED, change, fixture_with_settings, green, ran, run, write_config};
use support::skip::{WORKFLOW, simulator};
use support::validate::validate;

const TRIGGERS: &str = "    triggers:\n      pushes: [main, 'release/**', '!release/old/**']\n      \
                        tags: ['v*']\n      pull_requests: [main]\n      schedules:\n        \
                        - { name: nightly, cron: '0 3 * * *' }\n      manual: true\n";

fn on(repo: &FixtureRepo) -> Value {
    let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    workflow["on"].clone()
}

fn yaml(text: &str) -> Value {
    serde_yaml::from_str(text).unwrap()
}

fn push(branch: &str, sha: &str) -> Event {
    Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    }
}

fn tag(name: &str, sha: &str) -> Event {
    Event::TagPush {
        tag: name.into(),
        sha: sha.into(),
    }
}

fn dispatch(sha: &str, force: bool) -> Event {
    let mut inputs = BTreeMap::new();
    inputs.insert("cigen_force".to_string(), force.to_string());
    Event::Dispatch {
        branch: "main".into(),
        sha: sha.into(),
        inputs,
    }
}

#[test]
fn triggers_render_as_githubs_on() {
    let repo = fixture_with_settings(TRIGGERS);
    assert_eq!(
        on(&repo),
        yaml(
            "push:\n  branches: [main, 'release/**', '!release/old/**']\n  tags: ['v*']\n\
             pull_request:\n  branches: [main]\nmerge_group:\n  branches: [main]\n\
             schedule:\n  - cron: '0 3 * * *'\n\
             workflow_dispatch:\n  inputs:\n    cigen_force:\n      \
             description: Run every job, even one that passed before with the same inputs\n      \
             type: boolean\n      default: false\n"
        )
    );
    let any = fixture_with_settings("    triggers:\n      pull_requests: true\n");
    assert_eq!(
        on(&any),
        yaml("pull_request: {}\nmerge_group: {}\n"),
        "`true` takes any base branch, and merge queues as the default does"
    );
}

#[test]
fn a_push_runs_only_on_the_branches_and_tags_the_patterns_select() {
    let repo = fixture_with_settings(TRIGGERS);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    for (event, triggered) in [
        (push("main", &sha), true),
        (push("release/1.0", &sha), true),
        (push("release/old/1.0", &sha), false),
        (push("feature", &sha), false),
        (tag("v1.0", &sha), true),
        (tag("nightly-1", &sha), false),
    ] {
        let report = sim.run(WORKFLOW, &event).unwrap();
        assert_eq!(report.triggered, triggered, "{event:?}\n{report}");
        if triggered {
            green(&report);
        }
    }
}

#[test]
fn a_scheduled_run_runs_every_job_and_a_manual_one_only_when_forced() {
    let repo = fixture_with_settings(TRIGGERS);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push("main", &sha)));
    assert!(ran(&run(&mut sim, &push("main", &sha))).is_empty());

    let schedule = Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
        sha: sha.clone(),
    };
    let scheduled = run(&mut sim, &schedule);
    green(&scheduled);
    assert_eq!(ran(&scheduled), PLANNED, "a scheduled run never skips");

    let manual = run(&mut sim, &dispatch(&sha, false));
    green(&manual);
    assert!(ran(&manual).is_empty(), "a manual run skips what passed");
    let forced = run(&mut sim, &dispatch(&sha, true));
    green(&forced);
    assert_eq!(ran(&forced), PLANNED, "`cigen_force` runs every job");
}

#[test]
fn changing_the_triggers_never_hides_a_changed_input() {
    let repo = fixture_with_settings(TRIGGERS);
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    green(&run(&mut sim, &push("main", &first)));

    // New triggers and a changed input in one commit: the changed input's jobs run. A
    // workflow's settings are in every one of its jobs' hashes, triggers too (as a GitHub `on:`
    // always was), so here every job runs once.
    let triggers = |settings: &str| {
        write_config(&repo, "", settings, "", "");
        repo.generate();
    };
    triggers("    triggers:\n      pushes: [main, 'hotfix/*']\n      pull_requests: true\n");
    let changed = change(&repo, "src/build.sh", "echo building differently\n");
    let report = run(&mut sim, &push("main", &changed));
    green(&report);
    assert_eq!(ran(&report), PLANNED, "{report}");
    assert!(ran(&run(&mut sim, &push("main", &changed))).is_empty());

    // Under the new triggers, a changed input still runs its job and the jobs that need it.
    let input = change(&repo, "src/build.sh", "echo building a third way\n");
    let report = run(&mut sim, &push("hotfix/1", &input));
    green(&report);
    assert_eq!(ran(&report), ["build", "test"], "{report}");

    // Triggers changed on their own run every job once, as any workflow setting does.
    triggers("    triggers:\n      pushes: [main]\n      pull_requests: true\n");
    let retriggered = repo.commit("only the triggers change");
    let report = run(&mut sim, &push("main", &retriggered));
    green(&report);
    assert_eq!(ran(&report), PLANNED, "{report}");
}

fn config(workflow: &str, provider: &str) -> String {
    format!(
        "provider: {provider}\nworkflows:\n  ci:\n{workflow}    jobs:\n      build:\n        \
         image: rust:latest\n        steps:\n          - run: make\n"
    )
}

#[track_caller]
fn refused(workflow: &str, provider: &str, says: &str) {
    let (valid, errors) = validate(&config(workflow, provider));
    assert!(!valid, "{workflow}");
    assert!(
        errors
            .iter()
            .any(|(code, _, message)| code == "invalid_triggers" && message.contains(says)),
        "{workflow}: {errors:?}"
    );
}

#[test]
fn bad_triggers_are_errors_with_a_fix() {
    let github = "github";
    refused(
        "    triggers:\n      pushes: [main]\n    github:\n      on: push\n",
        github,
        "both `triggers:` and an `on:`",
    );
    refused(
        "    triggers:\n      pushes: ['[a-Z]']\n",
        github,
        "a-z, A-Z or 0-9",
    );
    refused(
        "    triggers:\n      tags: ['!v0*']\n",
        github,
        "at least one pattern without `!`",
    );
    refused("    triggers:\n      pushes: []\n", github, "empty list");
    refused("    triggers: {}\n", github, "names nothing");
    refused(
        "    triggers:\n      pull_requests: false\n",
        github,
        "turns nothing off",
    );
    refused(
        "    triggers:\n      schedules:\n        - { name: n, cron: '0 3 * *' }\n",
        github,
        "has 4 fields",
    );
    refused(
        "    triggers:\n      schedules:\n        - { name: n, cron: '0 3 * * *' }\n        - { name: n, cron: '0 4 * * *' }\n",
        github,
        "two schedules are named `n`",
    );
    let (valid, errors) = validate(&config(
        "    triggers:\n      pushes: [main, 'release/**', '!release/old']\n      pull_requests: true\n",
        github,
    ));
    assert!(valid, "{errors:?}");
}

/// `cigen validate --format json`'s warnings for a whole config, as `(code, message)`.
fn warnings_for(text: &str) -> Vec<(String, String)> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("cigen.yml"), text).unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/a"), "a").unwrap();
    let output = support::cigen()
        .current_dir(dir.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], true, "{report}");
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|warning| {
            let field = |name: &str| warning[name].as_str().unwrap().to_string();
            (field("code"), field("message"))
        })
        .collect()
}

fn job(name: &str) -> String {
    format!(
        "    jobs:\n      {name}:\n        image: rust:latest\n        \
         inputs: ['src/**']\n        steps:\n          - run: make\n"
    )
}

/// `cigen validate --format json`'s warning codes for a `skip: planner` workflow on GitHub.
fn warnings(workflow: &str) -> Vec<String> {
    warnings_for(&format!(
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n{workflow}{}",
        job("build")
    ))
    .into_iter()
    .map(|(code, _)| code)
    .collect()
}

#[test]
fn a_gate_kept_off_pull_requests_is_a_warning() {
    assert_eq!(
        warnings("    triggers:\n      pushes: [main]\n      manual: true\n"),
        ["gate_without_pull_requests"]
    );
    assert!(
        warnings("    triggers:\n      pushes: [main]\n      pull_requests: true\n").is_empty()
    );
    assert!(warnings("").is_empty(), "the default runs on pull requests");
    assert!(
        warnings("    triggers:\n      schedules:\n        - { name: nightly, cron: '0 3 * * *' }\n      manual: true\n")
            .is_empty(),
        "no push starts it, so no branch's commits carry its gate"
    );
}

#[test]
fn the_warning_names_each_providers_gate() {
    let triggers = "    triggers:\n      pushes: [main]\n";
    // GitHub Actions has a gate only in a `skip: planner` workflow.
    let workflow = |name: &str, providers: &str, settings: &str, job_name: &str| {
        let skip = if providers.contains("github") {
            "    skip: planner\n"
        } else {
            ""
        };
        format!("  {name}:\n{skip}{settings}{}", job(job_name))
    };
    let two = |providers: &str| {
        format!(
            "provider: [{providers}]\nworkflows:\n{}{}",
            workflow("a", providers, triggers, "build"),
            workflow("b", providers, "", "lint")
        )
    };
    let messages = |text: &str| -> Vec<String> {
        warnings_for(text)
            .into_iter()
            .filter(|(code, _)| code == "gate_without_pull_requests")
            .map(|(_, message)| message)
            .collect()
    };
    let circleci = messages(&two("circleci"));
    assert_eq!(circleci.len(), 1, "{circleci:?}");
    assert!(
        circleci[0].contains("(`cigen_gate_a` on CircleCI)"),
        "{circleci:?}"
    );
    let both = messages(&two("github, circleci"));
    assert_eq!(both.len(), 1, "{both:?}");
    assert!(
        both[0].contains("(`cigen_gate_a` on GitHub Actions, and `cigen_gate_a` on CircleCI)"),
        "{both:?}"
    );
    let one = messages(&format!(
        "provider: [github, circleci]\nworkflows:\n{}",
        workflow("a", "github, circleci", triggers, "build")
    ));
    assert!(
        one[0].contains("(`cigen_gate` on GitHub Actions, and `cigen_gate` on CircleCI)"),
        "{one:?}"
    );
    let every_branch = messages(&format!(
        "provider: circleci\nworkflows:\n{}",
        workflow(
            "a",
            "circleci",
            "    triggers:\n      pushes: ['**']\n",
            "build"
        )
    ));
    assert!(
        every_branch.is_empty(),
        "a CircleCI pipeline on a pull request's branch runs it: {every_branch:?}"
    );
}

#[test]
fn a_merge_queue_runs_only_for_the_pull_requests_base_branches() {
    let repo = fixture_with_settings("    triggers:\n      pull_requests: [main]\n");
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    for (base, triggered) in [("main", true), ("develop", false)] {
        let event = Event::MergeGroup {
            number: 7,
            base: base.into(),
            sha: sha.clone(),
        };
        let report = sim.run(WORKFLOW, &event).unwrap();
        assert_eq!(report.triggered, triggered, "{base}\n{report}");
    }
}

/// The warning names the check a workflow's `gate_name` gives its gate (#577): that's the check a
/// project requires.
#[test]
fn the_warning_names_the_gate_name() {
    let messages: Vec<String> = warnings_for(&format!(
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    planner:\n      gate_name: \
         ci-required\n    triggers:\n      pushes: [main]\n{}",
        job("build")
    ))
    .into_iter()
    .filter(|(code, _)| code == "gate_without_pull_requests")
    .map(|(_, message)| message)
    .collect();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].contains("(`ci-required` on GitHub Actions)"),
        "{messages:?}"
    );
}
