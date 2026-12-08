use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// Job step. Every key a step is given is kept: keys cigen doesn't model go in `extra` and are
/// passed to the provider untouched, never dropped. Read by `step_parse`.
#[derive(Debug, Clone, Serialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum Step {
    /// A provider's own reference, such as a GitHub action
    Uses(UsesStep),

    /// Runs a command: `run: <command>` or `run: { name, command }`, with optional keys beside it
    Run(RunStep),

    /// CircleCI restore_cache step
    RestoreCache {
        restore_cache: RestoreCacheDefinition,
    },

    /// CircleCI save_cache step
    SaveCache { save_cache: SaveCacheDefinition },

    /// Where the job's modules put their steps: `- modules: [ruby]` or `- modules: all`. In a job's
    /// own `steps:`, or a command's, which is then put into each job that uses it
    /// (`config::inline_commands`); generation replaces it with the modules' steps.
    Modules {
        modules: super::placement::ModulePlacement,
    },

    /// Any other step type (a command, or a provider-specific step) - preserved as raw YAML value
    Custom(#[schemars(with = "serde_json::Value")] Value),
}

/// A run step: `- name: Test` / `run: cargo test`, or `- run: { name: Test, command: cargo test }`
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct RunStep {
    /// The command, or a mapping with the command and its options
    pub run: RunCommand,

    /// Step name (optional)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    /// Environment variables for this step: text, numbers or booleans, each passed on as text
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "super::env::deserialize"
    )]
    #[schemars(with = "BTreeMap<String, super::env::EnvValue>")]
    pub env: BTreeMap<String, String>,

    /// Conditional execution
    #[serde(default, rename = "if", skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,

    /// Every other key (`id`, `shell`, `working-directory`, ...), passed through untouched
    #[serde(flatten)]
    #[schemars(with = "BTreeMap<String, serde_json::Value>")]
    pub extra: BTreeMap<String, Value>,
}

/// The value of `run:`
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum RunCommand {
    Command(String),
    Options(RunStepOptions),
}

impl RunCommand {
    /// The command, wherever it was written.
    pub fn command(&self) -> &str {
        match self {
            RunCommand::Command(command) => command,
            RunCommand::Options(options) => &options.command,
        }
    }
}

/// Run step options (for `run: { name, command }`)
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct RunStepOptions {
    /// Step name (optional)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    /// Command to run
    pub command: String,

    /// Environment variables for this step: text, numbers or booleans, each passed on as text
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "super::env::deserialize"
    )]
    #[schemars(with = "BTreeMap<String, super::env::EnvValue>")]
    pub env: BTreeMap<String, String>,

    /// Conditional execution
    #[serde(default, rename = "if", skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,

    /// Every other key (`working_directory`, `when`, ...), passed through untouched
    #[serde(flatten)]
    #[schemars(with = "BTreeMap<String, serde_json::Value>")]
    pub extra: BTreeMap<String, Value>,
}

/// A provider's own reference, such as a GitHub action (`uses: actions/checkout@v7`), passed
/// through. Modules are listed under a job's `modules:`, never here.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct UsesStep {
    /// Step name
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    /// The reference, with its version (`actions/setup-node@v7`)
    pub uses: String,

    /// Inputs
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, serde_json::Value>")]
    pub with: BTreeMap<String, serde_yaml::Value>,

    /// Conditional execution
    #[serde(default, rename = "if")]
    pub condition: Option<String>,

    /// Every other key (`id`, `env`, `continue-on-error`, ...), passed through untouched
    #[serde(flatten)]
    #[schemars(with = "BTreeMap<String, serde_json::Value>")]
    pub extra: BTreeMap<String, Value>,
}

/// Artifact definition
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Artifact {
    /// Glob pattern for artifact paths
    pub path: String,

    /// Retention period (e.g., "7d", "30d")
    #[serde(default)]
    pub retention: Option<String>,
}

/// restore_cache step options
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct RestoreCacheDefinition {
    #[serde(default)]
    pub name: Option<String>,

    #[serde(default)]
    pub key: Option<String>,

    #[serde(default)]
    pub keys: Vec<String>,

    #[serde(default)]
    pub restore_keys: Vec<String>,

    #[serde(default, flatten)]
    #[schemars(with = "BTreeMap<String, serde_json::Value>")]
    pub extra: BTreeMap<String, Value>,
}

/// save_cache step options
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct SaveCacheDefinition {
    #[serde(default)]
    pub name: Option<String>,

    #[serde(default)]
    pub key: Option<String>,

    #[serde(default)]
    pub paths: Vec<String>,

    #[serde(default, flatten)]
    #[schemars(with = "BTreeMap<String, serde_json::Value>")]
    pub extra: BTreeMap<String, Value>,
}

#[cfg(test)]
mod tests {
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
}
