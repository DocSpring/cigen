use super::*;

#[test]
fn test_simple_run_step() {
    let yaml = "run: bundle exec rspec";

    let step: Step = serde_yaml::from_str(yaml).unwrap();
    match step {
        Step::Run(RunStep {
            run: RunCommand::Command(run),
            ..
        }) => {
            assert_eq!(run, "bundle exec rspec");
        }
        _ => panic!("Expected a run step"),
    }
}

#[test]
fn test_run_step_with_name() {
    let yaml = r#"
run:
  name: Run tests
  command: bundle exec rspec
"#;

    let step: Step = serde_yaml::from_str(yaml).unwrap();
    match step {
        Step::Run(RunStep {
            run: RunCommand::Options(run),
            ..
        }) => {
            assert_eq!(run.name, Some("Run tests".to_string()));
            assert_eq!(run.command, "bundle exec rspec");
        }
        _ => panic!("Expected a run step with options"),
    }
}

#[test]
fn test_uses_step() {
    let yaml = r#"
uses: docker/build@>=1.1
with:
  context: .
  push: false
"#;

    let step: Step = serde_yaml::from_str(yaml).unwrap();
    match step {
        Step::Uses(uses) => {
            assert_eq!(uses.uses, "docker/build@>=1.1");
            assert!(uses.with.contains_key("context"));
        }
        _ => panic!("Expected Uses"),
    }
}

#[test]
fn test_artifact() {
    let yaml = r#"
path: dist/**
retention: 7d
"#;

    let artifact: Artifact = serde_yaml::from_str(yaml).unwrap();
    assert_eq!(artifact.path, "dist/**");
    assert_eq!(artifact.retention, Some("7d".to_string()));
}

#[test]
fn test_restore_cache_step() {
    let yaml = r#"
restore_cache:
  name: restore gems
  keys:
    - gems-v1
"#;

    let step: Step = serde_yaml::from_str(yaml).unwrap();
    match step {
        Step::RestoreCache { restore_cache } => {
            assert_eq!(restore_cache.name.as_deref(), Some("restore gems"));
            assert_eq!(restore_cache.keys, vec!["gems-v1"]);
        }
        _ => panic!("Expected RestoreCache"),
    }
}

#[test]
fn test_custom_step() {
    let yaml = r#"
store_artifacts:
  path: log
"#;

    let step: Step = serde_yaml::from_str(yaml).unwrap();
    match step {
        Step::Custom(value) => {
            assert!(matches!(value, Value::Mapping(_)));
        }
        _ => panic!("Expected Custom"),
    }
}

#[test]
fn run_steps_keep_their_name_and_every_other_key() {
    let yaml = r#"
name: Build
id: build
run: cargo build
shell: bash
working-directory: crates/core
"#;
    let step: Step = serde_yaml::from_str(yaml).unwrap();
    let Step::Run(run) = step else {
        panic!("Expected a run step, got {step:?}");
    };
    assert_eq!(run.name.as_deref(), Some("Build"));
    assert_eq!(
        run.extra.keys().collect::<Vec<_>>(),
        vec!["id", "shell", "working-directory"]
    );
}

#[test]
fn run_options_keep_every_other_key() {
    let yaml = r#"
run:
  name: Serve
  command: rails s
  background: true
"#;
    let step: Step = serde_yaml::from_str(yaml).unwrap();
    let Step::Run(RunStep {
        run: RunCommand::Options(options),
        ..
    }) = step
    else {
        panic!("Expected a run step with options, got {step:?}");
    };
    assert_eq!(options.extra.get("background"), Some(&Value::Bool(true)));
}

#[test]
fn uses_steps_keep_their_name_and_every_other_key() {
    let yaml = r#"
name: Setup Node.js
id: node
uses: actions/setup-node@v4
with:
  node-version: "20"
continue-on-error: true
"#;
    let step: Step = serde_yaml::from_str(yaml).unwrap();
    let Step::Uses(uses) = step else {
        panic!("Expected a uses step, got {step:?}");
    };
    assert_eq!(uses.name.as_deref(), Some("Setup Node.js"));
    assert_eq!(
        uses.extra.keys().collect::<Vec<_>>(),
        vec!["continue-on-error", "id"]
    );
}

#[test]
fn a_plain_run_step_serializes_as_before() {
    let step: Step = serde_yaml::from_str("run: cargo test").unwrap();
    assert_eq!(
        serde_json::to_string(&step).unwrap(),
        r#"{"run":"cargo test"}"#
    );
}
