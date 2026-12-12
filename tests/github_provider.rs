//! What the GitHub provider renders from the config: commands inlined with their parameters,
//! services as service containers, the top-level `github:` block in every workflow, and an error
//! (never a silent drop) for a step it can't render.

mod support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

/// Runs `cigen generate` on a `cigen.yml` and returns the generated `ci` workflow, or stderr.
fn generate(config: &str) -> Result<Value, String> {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config);
    let output = support::cigen()
        .args(["generate"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    Ok(serde_yaml::from_str(&workflow).unwrap())
}

fn steps(workflow: &Value, job: &str) -> Vec<Value> {
    workflow["jobs"][job]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter(|step| step.get("uses").and_then(Value::as_str) != Some(cigen::actions::CHECKOUT))
        .cloned()
        .collect()
}

fn yaml(text: &str) -> Value {
    serde_yaml::from_str(text).unwrap()
}

const COMMANDS: &str = r#"provider: github
# Only the command's own steps, without the speedups step.
runner_speedups: false
commands:
  setup_db:
    parameters:
      name: { type: string }
      user: { type: string, default: app }
    steps:
      - name: Create << parameters.name >>
        run: createdb -U << parameters.user >> << parameters.name >>
      - announce: { what: "<< parameters.name >> is ready" }
  announce:
    parameters:
      what: { type: string }
    steps:
      - run: echo "<< parameters.what >>"
workflows:
  ci:
    jobs:
      test:
        steps:
          - setup_db: { name: test_db }
          - run: cargo test
"#;

#[test]
fn command_steps_are_inlined_with_their_parameters() {
    let workflow = generate(COMMANDS).unwrap();
    assert_eq!(
        steps(&workflow, "test"),
        vec![
            yaml("name: Create test_db\nrun: createdb -U app test_db"),
            yaml("run: echo \"test_db is ready\""),
            yaml("run: cargo test"),
        ]
    );
}

#[test]
fn command_errors_name_the_job_and_step() {
    let error =
        generate(&COMMANDS.replace("- setup_db: { name: test_db }", "- setup_db")).unwrap_err();
    assert!(error.contains("job 'test'"), "{error}");
    assert!(error.contains("step 1 (command 'setup_db')"), "{error}");
    assert!(
        error.contains("needs a value for parameter 'name'"),
        "{error}"
    );

    let error = generate(&COMMANDS.replace(
        "- run: echo \"<< parameters.what >>\"",
        "- setup_db: { name: x }",
    ))
    .unwrap_err();
    assert!(
        error.contains("uses itself (setup_db → announce → setup_db)"),
        "{error}"
    );
}

#[test]
fn steps_github_cannot_run_are_errors() {
    let config = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        steps:\n          - run: make\n          - store_artifacts: { path: logs }\n";
    let error = generate(config).unwrap_err();
    assert!(error.contains("job 'test'"), "{error}");
    assert!(error.contains("step 2"), "{error}");
    assert!(
        error.contains("`store_artifacts` is not a step GitHub Actions can run"),
        "{error}"
    );

    let config = config.replace(
        "- store_artifacts: { path: logs }",
        "- restore_cache: { key: gems }",
    );
    let error = generate(&config).unwrap_err();
    assert!(
        error.contains("`restore_cache` is a CircleCI step"),
        "{error}"
    );
}

#[test]
fn named_services_become_service_containers() {
    let config = r#"provider: github
services:
  db:
    image: postgres:16
    environment: { POSTGRES_PASSWORD: secret }
  cache:
    image: redis:7
workflows:
  ci:
    jobs:
      test:
        image: rust:latest
        services: [db]
        steps:
          - run: cargo test
"#;
    let workflow = generate(config).unwrap();
    assert_eq!(
        workflow["jobs"]["test"]["services"],
        yaml("db:\n  image: postgres:16\n  env: { POSTGRES_PASSWORD: secret }")
    );

    let error = generate(&config.replace("services: [db]", "services: [search]")).unwrap_err();
    assert!(
        error.contains("service `search` isn't defined under the top-level `services`"),
        "{error}"
    );
}

#[test]
fn the_top_level_github_block_applies_to_every_workflow() {
    // The workflow's `env:` alone: the speedups script joins it (`tests/runner_speedups.rs`).
    let config = r#"provider: github
runner_speedups: false
github:
  permissions: { contents: read }
  env: { CI: "true" }
workflows:
  ci:
    github:
      env: { ONLY: ci }
    jobs:
      test:
        steps:
          - run: cargo test
"#;
    let workflow = generate(config).unwrap();
    assert_eq!(workflow["permissions"], yaml("contents: read"));
    assert_eq!(
        workflow["env"],
        yaml("ONLY: ci"),
        "a workflow's own keys win"
    );
}

#[test]
fn the_header_and_hash_step_name_the_real_config() {
    let config = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n          - run: cargo test\n";
    let generate_named = |name: &str, args: &[&str]| {
        let repo = FixtureRepo::new();
        repo.write(name, config);
        let output = support::cigen()
            .arg("generate")
            .args(args)
            .current_dir(repo.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap()
    };

    let workflow = generate_named("cigen.yml", &[]);
    assert!(
        workflow.contains("# Source: cigen.yml\n# Regenerate with: cigen generate\n"),
        "{workflow}"
    );
    assert!(!workflow.contains("--config"), "{workflow}");

    let workflow = generate_named("ci.yml", &["--config", "ci.yml"]);
    assert!(
        workflow.contains("# Source: ci.yml\n# Regenerate with: cigen generate --config ci.yml\n"),
        "{workflow}"
    );
    assert!(
        workflow.contains("--job test --config ci.yml"),
        "{workflow}"
    );
}
