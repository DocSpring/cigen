//! The config document as written: the shape of `cigen.yml`, and of `.cigen/` once the
//! loader has merged its files. `crate::config` reads the top level with `ConfigDocument`,
//! then checks each command, workflow and job separately so errors can name their file.
//! The published JSON schema is generated from these types (`super::json`).

use schemars::JsonSchema;
use serde::Deserialize;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

use super::command::CommandDefinition;
use super::install::CigenInstall;
use super::job::Job;
use super::workflow::WorkflowConfig;

/// A cigen config.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "cigen config")]
pub struct ConfigDocument {
    /// The JSON schema this file follows, for editors. cigen ignores it.
    #[serde(rename = "$schema", default)]
    pub schema: Option<String>,

    /// The CI provider(s) to generate for. Required in `cigen.yml` or `.cigen/config.yml`.
    #[serde(default)]
    #[schemars(with = "Option<ProviderNames>")]
    pub provider: Option<Value>,

    /// Named groups of inputs. Jobs and other groups reference them as `@name`.
    #[serde(default)]
    pub input_groups: BTreeMap<String, Vec<String>>,

    /// Give each job only its own toolchains' pins and lockfiles: those of its modules and of
    /// the commands it visibly runs, or every toolchain's when it runs something cigen can't see
    /// into. A narrowed job reruns less often, and skips wrongly if one of its tools starts
    /// another toolchain's tools without cigen seeing it (a Rust test that shells out to `pnpm`).
    /// Off by default; a job's own `narrow_inputs` overrides it.
    #[serde(default)]
    pub narrow_inputs: bool,

    /// Service containers jobs can name, passed to the provider as written
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, serde_json::Value>")]
    pub services: Mapping,

    /// Reusable commands, by name
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, CommandDefinition>")]
    pub commands: Mapping,

    /// Workflows, by name
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, WorkflowDocument>")]
    pub workflows: Mapping,

    /// How generated workflows get cigen onto the runner: `release` (the default) or
    /// `{ job: <id> }`
    #[serde(default)]
    pub cigen_install: CigenInstall,

    /// Top-level keys passed untouched to GitHub Actions
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Map<String, serde_json::Value>>")]
    pub github: Option<Mapping>,

    /// Top-level keys passed untouched to CircleCI
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Map<String, serde_json::Value>>")]
    pub circleci: Option<Mapping>,
}

/// A workflow: its settings and its jobs. The loader takes `jobs` out and reads the rest as
/// `WorkflowConfig`, so this type only describes the shape for the schema.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "cigen workflow")]
pub struct WorkflowDocument {
    #[serde(flatten)]
    pub settings: WorkflowConfig,

    /// The workflow's jobs, by id. Ids are unique across workflows.
    #[serde(default)]
    pub jobs: BTreeMap<String, Job>,
}

/// One provider or a list of them.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum ProviderNames {
    One(ProviderName),
    Many(Vec<ProviderName>),
}

#[derive(JsonSchema)]
#[serde(rename_all = "lowercase")]
#[allow(dead_code)]
enum ProviderName {
    Github,
    Circleci,
}
