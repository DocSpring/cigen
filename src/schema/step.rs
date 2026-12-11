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

    /// Why this step's effects are covered by the job's inputs although cigen can't read all of
    /// it (`crate::inputs::trust`): its refusals become notes, and later steps are read as if it
    /// changed nothing. The reason and the step's text are hashed; the key never reaches the
    /// generated workflow. `config::trust_inputs` checks it's text (`Value` here, so one with no
    /// reason or with a number is an error naming the step).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schemars(with = "Option<String>")]
    pub trust_inputs: Option<Value>,

    /// Every other key (`id`, `shell`, `working-directory`, ...), passed through untouched
    #[serde(flatten)]
    #[schemars(with = "BTreeMap<String, serde_json::Value>")]
    pub extra: BTreeMap<String, Value>,
}

/// A key that's present, even as `null` (`trust_inputs:` with nothing after it), so a check can
/// refuse it.
fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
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

    /// Why this step's effects are covered by the job's inputs although cigen can't read all of
    /// it (a local action it can't place, say), as on a `run:` step. Never reaches the generated
    /// workflow.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schemars(with = "Option<String>")]
    pub trust_inputs: Option<Value>,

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
mod tests;
