//! Where the java module saves its caches on GitHub Actions: only on `save_branch`, under a
//! trigger that runs its own ref's code. One step per job works that out (`java_save`), before
//! any of the job's own steps, and every save step and setup-java's `cache-read-only` read its
//! output, so the condition is written once per job rather than once per save.

mod support;

use cigen_mockci::{Event, RunReport};
use support::java::*;
use support::skip::{WORKFLOW, push};

/// The steps that run only where the module saves.
const SAVES: [&str; 2] = [
    "Remove the project's artifacts and SNAPSHOTs before saving",
    "Save Maven's repository",
];

fn saves(run: &RunReport) -> Vec<bool> {
    SAVES.iter().map(|step| run.job("test").ran(step)).collect()
}

#[test]
fn a_pull_request_saves_nothing_and_a_push_to_the_default_branch_saves() {
    let repo = fixture("");
    let (mut sim, _releases) = github_simulator(&repo);
    let first = repo.commit("initial");
    let pull_request = Event::PullRequest {
        number: 1,
        head: "feature-1".into(),
        base: "main".into(),
        sha: first.clone(),
    };
    let run = sim.run(WORKFLOW, &pull_request).unwrap();
    assert!(run.job("test").ran(BUILD), "{run}");
    assert_eq!(saves(&run), [false, false], "{run}");

    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(run.job("test").ran(BUILD), "{run}");
    assert_eq!(saves(&run), [true, true], "{run}");
}

#[test]
fn another_save_branch_saves_only_there() {
    let repo = fixture(": {save_branch: release}");
    let (mut sim, _releases) = github_simulator(&repo);
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(run.job("test").ran(BUILD), "{run}");
    assert_eq!(saves(&run), [false, false], "{run}");
}

#[test]
fn the_save_condition_is_written_once_per_job() {
    // In a container the steps are inline: one step works the condition out.
    let repo = fixture_for("github", "eclipse-temurin:21", "");
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert_eq!(
        workflow
            .matches("github.event.repository.default_branch")
            .count(),
        1,
        "{workflow}"
    );
    let parsed: serde_yaml::Value = serde_yaml::from_str(&workflow).unwrap();
    let steps = parsed["jobs"]["test"]["steps"].as_sequence().unwrap();
    let position = |name: &str| {
        steps
            .iter()
            .position(|step| step["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("no step `{name}`\n{workflow}"))
    };
    let save = steps
        .iter()
        .position(|step| step["id"].as_str() == Some("java_save"))
        .unwrap_or_else(|| panic!("no `java_save` step\n{workflow}"));
    // Before the job's own steps, whose code could otherwise write its output.
    assert!(save < position(BUILD), "{workflow}");
    // The save reads the restore's key rather than repeating it.
    let save_step = &steps[position("Save Maven's repository")];
    assert_eq!(
        save_step["with"]["key"].as_str(),
        Some("${{ steps.maven_cache.outputs.cache-primary-key }}"),
        "{workflow}"
    );
}

#[test]
fn on_a_runner_the_restore_action_works_the_condition_out_once() {
    let repo = fixture("");
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert!(
        !workflow.contains("github.event.repository.default_branch"),
        "{workflow}"
    );
    let restore =
        std::fs::read_to_string(repo.path().join(".github/cigen/java-restore/action.yml")).unwrap();
    assert_eq!(
        restore
            .matches("github.event.repository.default_branch")
            .count(),
        1,
        "{restore}"
    );
    // The save action reads what the restore action found, never the condition again.
    let save =
        std::fs::read_to_string(repo.path().join(".github/cigen/java-save/action.yml")).unwrap();
    assert!(!save.contains("github.event_name"), "{save}");
    assert!(
        workflow.contains("restore: ${{ toJSON(steps.cigen_java.outputs) }}"),
        "{workflow}"
    );
}
