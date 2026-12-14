use super::*;
use crate::plugin::protocol;
use std::collections::BTreeMap;

fn create_simple_config() -> schema::CigenConfig {
    let job: schema::Job = serde_yaml::from_str("steps:\n  - run: bundle exec rspec\n").unwrap();
    schema::CigenConfig {
        providers: vec!["github".to_string()],
        jobs: BTreeMap::from([("test".to_string(), job)]),
        ..Default::default()
    }
}

#[test]
fn test_config_to_proto() {
    let config = create_simple_config();
    let proto = config_to_proto(&config, "github", "cigen.yml");

    assert_eq!(proto.version, "1");
    assert_eq!(proto.jobs.len(), 1);
    assert_eq!(proto.jobs[0].id, "test");
    assert_eq!(proto.jobs[0].steps.len(), 1);
}

#[test]
fn test_step_conversion() {
    let simple_run: schema::Step = serde_yaml::from_str("run: echo hello").unwrap();

    let proto = step_to_proto(&simple_run);
    match proto.step_type {
        Some(protocol::step::StepType::Run(run)) => {
            assert_eq!(run.command, "echo hello");
        }
        _ => panic!("Expected Run step"),
    }
}

#[test]
fn test_custom_step_conversion() {
    let value: Value = serde_yaml::from_str(
        r#"
store_artifacts:
  path: logs
"#,
    )
    .unwrap();
    let step = schema::Step::Custom(value);

    let proto = step_to_proto(&step);
    match proto.step_type {
        Some(protocol::step::StepType::Custom(custom)) => {
            assert_eq!(custom.kind, "store_artifacts");
        }
        other => panic!("Expected custom step, got {:?}", other),
    }
}

#[test]
fn run_step_keys_beside_and_inside_run_are_kept() {
    let step: schema::Step = serde_yaml::from_str(
        "name: Outer\nshell: bash\nrun:\n  name: Inner\n  command: make\n  when: always\n",
    )
    .unwrap();
    let Some(protocol::step::StepType::Run(run)) = step_to_proto(&step).step_type else {
        panic!("Expected Run step");
    };
    assert_eq!(run.name, "Inner");
    assert_eq!(run.command, "make");
    assert_eq!(run.extra.get("shell").map(String::as_str), Some("bash"));
    assert_eq!(run.extra.get("when").map(String::as_str), Some("always"));
}

#[test]
fn uses_steps_keep_their_name() {
    let step: schema::Step =
        serde_yaml::from_str("name: Setup Node.js\nuses: actions/setup-node@v4\nid: node\n")
            .unwrap();
    let Some(protocol::step::StepType::Uses(uses)) = step_to_proto(&step).step_type else {
        panic!("Expected Uses step");
    };
    assert_eq!(uses.name, "Setup Node.js");
    assert_eq!(uses.extra.get("id").map(String::as_str), Some("node"));
}

/// #772: a block scalar at the end of a step's YAML keeps its own final newline, and a value
/// without one still loses the document's.
#[test]
fn a_steps_text_parses_back_to_exactly_what_the_config_says() {
    for yaml in [
        "commit_files:\n  pathspecs: |\n    [\"a\", \"b\"]\n",
        "run:\n  command: |\n    cat <<EOF\n    body\n    EOF\n",
        "when:\n  condition: true\n  steps:\n    - run: |\n        make\n",
        "plain",
        "run: make",
        "key: \"ends with a newline\\n\"",
    ] {
        let value: serde_yaml::Value = serde_yaml::from_str(yaml).unwrap();
        let text = steps::serialize_value(&value);
        let back: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
        assert_eq!(back, value, "{yaml:?} came back as {text:?}");
    }
    assert_eq!(steps::serialize_value(&"plain".into()), "plain");
}
