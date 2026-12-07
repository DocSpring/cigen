//! A workflow's `triggers:` on CircleCI (#36): `pushes`, `pull_requests` and `manual` render as
//! its workflow's `when:` in the continued config, and mockci runs the workflow only for the
//! pipelines they select. Triggers decide which pipelines run it, never what a run skips.

use crate::support;

use cigen_mockci::{Event, PipelineReport, Simulator};
use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;
use support::validate::validate;

const BUILD: &str = "    jobs:\n      build:\n        image: cimg/base:current\n        \
                     inputs: ['src/**']\n        steps:\n          - run:\n              \
                     name: Build\n              command: sh src/build.sh\n";

fn config(triggers: &str) -> String {
    format!("provider: circleci\nworkflows:\n  ci:\n{triggers}{BUILD}")
}

fn fixture(triggers: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(triggers))
        .write("src/build.sh", "echo building\n")
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    sim
}

fn generated(repo: &FixtureRepo, file: &str) -> Value {
    let text = std::fs::read_to_string(repo.path().join(".circleci").join(file)).unwrap();
    serde_yaml::from_str(&text).unwrap()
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

/// Whether the workflow ran, and if so whether `build` did its work.
fn build(report: &PipelineReport) -> Option<bool> {
    report
        .workflows
        .contains_key("ci")
        .then(|| report.ran("build"))
}

const PUSHES: &str =
    "    triggers:\n      pushes: [main, 'release/**', '!release/old/**']\n      manual: true\n";

#[test]
fn pushes_and_manual_render_as_the_workflows_when() {
    let repo = fixture(PUSHES);
    let main = generated(&repo, "main.yml");
    let branch = "<< pipeline.git.branch >>";
    let matches = |regex: &str| format!("{{matches: {{pattern: '{regex}', value: '{branch}'}}}}");
    assert_eq!(
        main["workflows"]["ci"]["when"],
        yaml(&format!(
            "or:\n  - and:\n      - or: [{}, {}]\n      - not: {}\n  - equal: [true, '<< pipeline.parameters.run_ci >>']\n",
            matches("^main$"),
            matches("^release/(?s:.*)$"),
            matches("^release/old/(?s:.*)$"),
        ))
    );
    let declared = yaml(
        "type: boolean\ndefault: false\ndescription: Run the `ci` workflow, whatever branch the pipeline is on\n",
    );
    assert_eq!(main["parameters"]["run_ci"], declared);
    assert_eq!(
        generated(&repo, "config.yml")["parameters"]["run_ci"],
        declared
    );
}

#[test]
fn a_pipeline_runs_the_workflow_only_where_the_triggers_select_it() {
    let repo = fixture(PUSHES);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    for (branch, runs) in [
        ("main", true),
        ("release/1.0", true),
        ("release/old/1.0", false),
        ("feature", false),
    ] {
        let report = sim.run_circleci(&push(branch, &sha)).unwrap();
        assert_eq!(build(&report).is_some(), runs, "{branch}\n{report}");
    }
    let mut manual = serde_json::Map::new();
    manual.insert("run_ci".into(), serde_json::Value::Bool(true));
    let report = sim
        .run_circleci_with(&push("feature", &sha), manual)
        .unwrap();
    assert!(
        build(&report).is_some(),
        "a manual run on any branch\n{report}"
    );
}

#[test]
fn pull_requests_run_on_every_branch() {
    let repo = fixture("    triggers:\n      pushes: [main]\n      pull_requests: true\n");
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let pull_request = Event::PullRequest {
        number: 7,
        head: "feature".into(),
        base: "main".into(),
        sha: sha.clone(),
    };
    for event in [push("feature", &sha), pull_request] {
        let report = sim.run_circleci(&event).unwrap();
        assert!(build(&report).is_some(), "{event:?}\n{report}");
    }
}

#[test]
fn a_changed_input_runs_its_job_under_the_triggers() {
    let repo = fixture(PUSHES);
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert_eq!(
        build(&sim.run_circleci(&push("main", &first)).unwrap()),
        Some(true)
    );
    assert_eq!(
        build(&sim.run_circleci(&push("main", &first)).unwrap()),
        Some(false)
    );
    repo.write("src/build.sh", "echo building differently\n");
    let changed = repo.commit("change an input");
    assert_eq!(
        build(&sim.run_circleci(&push("release/2", &changed)).unwrap()),
        Some(true),
        "a changed input must run its job"
    );
}

/// Every scalar in a `when`: mockci counts the string `"false"` as false, as a substituted
/// boolean parameter, but CircleCI counts a quoted literal `'false'` as a non-empty string.
fn scalars(value: &Value, out: &mut Vec<Value>) {
    match value {
        Value::Mapping(map) => map.values().for_each(|v| scalars(v, out)),
        Value::Sequence(items) => items.iter().for_each(|v| scalars(v, out)),
        other => out.push(other.clone()),
    }
}

#[test]
fn no_when_holds_a_quoted_boolean() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\ncircleci:\n  parameters:\n    deploy: {{ type: boolean, default: false }}\nworkflows:\n  ci:\n    run_when:\n      - parameter: deploy\n        equals: true\n{}{BUILD}",
            PUSHES
        ),
    )
    .write("src/build.sh", "echo building\n")
    .generate();
    let mut found = Vec::new();
    scalars(
        &generated(&repo, "main.yml")["workflows"]["ci"]["when"],
        &mut found,
    );
    assert!(found.contains(&Value::Bool(true)), "{found:?}");
    for value in found {
        assert!(
            !matches!(value.as_str(), Some("true" | "false")),
            "a quoted boolean in a `when`: {value:?}"
        );
    }
}

#[test]
fn what_circleci_cant_render_is_an_error_or_a_warning() {
    for (triggers, says) in [
        (
            "    triggers:\n      tags: ['v*']\n",
            "`triggers: { tags }`",
        ),
        (
            "    triggers:\n      schedules:\n        - { name: n, cron: '0 3 * * *' }\n",
            "`triggers: { schedules }`",
        ),
    ] {
        let (valid, errors) = validate(&config(triggers));
        assert!(!valid, "{triggers}");
        assert!(
            errors
                .iter()
                .any(|(code, _, message)| code == "invalid_triggers" && message.contains(says)),
            "{errors:?}"
        );
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", &config(triggers))
            .write("src/build.sh", "echo building\n");
        let error = repo.try_generate().unwrap_err();
        assert!(
            error.contains(says),
            "generate must refuse, never drop: {error}"
        );
        assert!(!repo.path().join(".circleci").exists(), "{triggers}");
    }
    let collides = FixtureRepo::new();
    collides.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\ncircleci:\n  parameters:\n    run_ci: {{ type: boolean, default: false }}\nworkflows:\n  ci:\n{PUSHES}{BUILD}"
        ),
    );
    let error = collides.try_generate().unwrap_err();
    assert!(error.contains("declares it too"), "{error}");
}

#[test]
fn base_branches_are_a_warning_on_circleci() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("cigen.yml"),
        config("    triggers:\n      pull_requests: [main]\n"),
    )
    .unwrap();
    let output = support::cigen()
        .current_dir(dir.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let codes: Vec<&str> = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|warning| warning["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, ["circleci_ignores_pull_request_bases"], "{report}");
}
