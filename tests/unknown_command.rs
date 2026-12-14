//! #763: a step that calls a command no one defines passed `validate`, and `generate` failed
//! inside the provider with its own message and no file. Both now refuse it as
//! `unknown_command`, naming the command, the job or command whose step calls it, and the file.

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci\n";

const SETUP: &str = "steps:\n  - prepare_tools\n  - run: make deps\n";

const BUILD: &str = "image: cimg/base:current\nsteps:\n  - setup\n  - run: make\n";

fn project(setup: &str, build: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write(".cigen/commands/setup.yml", setup)
        .write(".cigen/workflows/ci/jobs/build.yml", build);
    repo
}

/// `validate --format json`: whether it's valid, and its `unknown_command` errors.
fn validate(repo: &FixtureRepo) -> (bool, Vec<Json>) {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    let errors = (report["errors"].as_array().unwrap().iter())
        .filter(|error| error["code"] == "unknown_command")
        .cloned()
        .collect();
    (report["valid"] == true, errors)
}

fn text(error: &Json, key: &str) -> String {
    error[key].as_str().unwrap_or_default().to_string()
}

#[test]
fn a_command_calling_an_undefined_command_is_refused_naming_it_and_where() {
    let repo = project(SETUP, BUILD);
    let (valid, errors) = validate(&repo);
    assert!(!valid);
    assert_eq!(errors.len(), 1, "{errors:?}");
    let message = text(&errors[0], "message");
    assert!(
        message.contains("command `setup`") && message.contains("`prepare_tools`"),
        "{message}"
    );
    assert!(
        text(&errors[0], "file").ends_with(".cigen/commands/setup.yml"),
        "{errors:?}"
    );
    assert_eq!(
        errors[0]["path"],
        serde_json::json!(["commands", "setup", "steps", "0"])
    );

    // `generate` refuses it too, before the provider runs.
    let output = support::cigen()
        .current_dir(repo.path())
        .arg("generate")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("commands/setup.yml") && stderr.contains("`prepare_tools`"),
        "{stderr}"
    );
    assert!(!stderr.contains("Cannot find a definition"), "{stderr}");
}

#[test]
fn a_job_calling_an_undefined_command_is_refused_with_the_closest_name() {
    let build = BUILD.replace("- setup", "- setpu: {}");
    let repo = project("steps:\n  - run: make deps\n", &build);
    let (valid, errors) = validate(&repo);
    assert!(!valid);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        text(&errors[0], "message").contains("job `build`"),
        "{errors:?}"
    );
    assert!(
        text(&errors[0], "file").ends_with("workflows/ci/jobs/build.yml"),
        "{errors:?}"
    );
    assert_eq!(text(&errors[0], "suggestion"), "Did you mean `setup`?");
}

#[test]
fn a_call_inside_a_when_step_is_checked() {
    let build = BUILD.replace(
        "- setup",
        "- when:\n      condition: << pipeline.parameters.deploy >>\n      steps:\n        - setup\n        - deploy_app",
    );
    let repo = project("steps:\n  - run: make deps\n", &build);
    let (_, errors) = validate(&repo);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        text(&errors[0], "message").contains("`deploy_app`"),
        "{errors:?}"
    );
    let path: Vec<&str> = (errors[0]["path"].as_array().unwrap().iter())
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(path[path.len() - 4..], ["0", "when", "steps", "1"]);
}

#[test]
fn circleci_steps_orb_commands_and_templates_are_not_commands_to_find() {
    let setup = "parameters:\n  then: { type: steps, default: [] }\nsteps:\n  - checkout\n  - setup_remote_docker: { docker_layer_caching: true }\n  - node/install: {}\n  - << parameters.then >>\n  - run: make deps\n";
    let repo = project(setup, BUILD);
    let (valid, errors) = validate(&repo);
    assert!(errors.is_empty(), "{errors:?}");
    assert!(valid);
}

/// #767: a command that fails to parse is reported once, by its parse error; a call to it isn't
/// also an `unknown_command`.
#[test]
fn a_call_to_a_command_that_fails_to_parse_adds_no_error() {
    let repo = project("steps: not-a-list\n", BUILD);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    let errors = report["errors"].as_array().unwrap();
    assert_eq!(report["valid"], false);
    assert!(
        errors
            .iter()
            .any(|error| text(error, "file").ends_with(".cigen/commands/setup.yml")),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .all(|error| error["code"] != "unknown_command"),
        "{errors:?}"
    );
}
