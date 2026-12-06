//! What every job and workflow in one generation shares: the config's commands, its service
//! definitions and the top-level `github:` block.
use anyhow::{Context as _, Result, bail};
use cigen::plugin::config_file::config_flag;
use cigen::plugin::protocol::{CigenSchema, CommandDefinition};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// How jobs get cigen onto the runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Install {
    /// Download the release with this version: the cigen that generated the workflow.
    Release { version: String },
    /// Take the `cigen-bin` artifact this job uploads.
    Job(String),
}

#[derive(Clone)]
pub(crate) struct Context<'a> {
    pub(crate) commands: &'a BTreeMap<String, CommandDefinition>,
    /// Top-level `services`, by name.
    pub(crate) services: Mapping,
    /// The top-level `github:` block, merged into every workflow's top level.
    pub(crate) workflow_defaults: Mapping,
    /// The config's path from the project root (`cigen.yml`, `.cigen`).
    pub(crate) config_file: String,
    /// What generated `cigen` commands append to find the config (empty for the default names).
    pub(crate) config_flag: String,
    pub(crate) install: Install,
    /// The workflow being rendered sets `defaults.run.working-directory` (itself, or through
    /// the top-level `github:` block). Set per workflow.
    pub(crate) workflow_working_directory: bool,
    /// The HTTP pass-record store `skip: planner` workflows use, if the config names one; the
    /// GitHub Actions cache otherwise.
    pub(crate) pass_store: Option<PassStore>,
    /// Each workflow's `planner: { runs_on }` labels, from the core (empty for none sent).
    pub(crate) planner_runners: BTreeMap<String, Vec<String>>,
}

/// `pass_store:` from the config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PassStore {
    pub(crate) url: String,
    pub(crate) generation: u32,
}

impl<'a> Context<'a> {
    /// `core_version` is the version of the cigen that is generating, from the handshake.
    pub(crate) fn from_schema(schema: &'a CigenSchema, core_version: &str) -> Result<Self> {
        // The core sends `services` and the top-level `github:` block's keys in one mapping.
        let mut raw = if schema.raw_config_yaml.trim().is_empty() {
            Mapping::new()
        } else {
            match serde_yaml::from_str(&schema.raw_config_yaml)
                .context("Failed to parse the top-level config")?
            {
                Value::Mapping(mapping) => mapping,
                Value::Null => Mapping::new(),
                other => bail!("Expected the top-level config to be a mapping, found {other:?}"),
            }
        };
        let services = match raw.remove("services") {
            Some(Value::Mapping(services)) => services,
            None | Some(Value::Null) => Mapping::new(),
            Some(other) => {
                bail!("`services` must be a mapping of names to services, found {other:?}")
            }
        };
        if raw.contains_key("jobs") {
            bail!(
                "The top-level `github:` block can't set `jobs`: cigen generates them. Define jobs under `workflows.<name>.jobs`."
            );
        }
        Ok(Self {
            commands: &schema.commands,
            services,
            workflow_defaults: raw,
            config_file: schema.config_file.clone(),
            config_flag: config_flag(&schema.config_file)?,
            install: install(schema, core_version)?,
            workflow_working_directory: false,
            pass_store: (!schema.pass_store_url.is_empty()).then(|| PassStore {
                url: schema.pass_store_url.clone(),
                generation: schema.pass_store_generation,
            }),
            planner_runners: schema
                .workflows
                .iter()
                .map(|workflow| (workflow.id.clone(), workflow.planner_runs_on.clone()))
                .collect(),
        })
    }
}

impl Context<'_> {
    /// The `runs-on` of workflow `workflow`'s planner and gate, which share it so the gate saves
    /// pass markers from the kind of runner the planner looks them up from: one label as a
    /// string, several as a list, `ubuntu-latest` when the config sets none.
    pub(crate) fn planner_runs_on(&self, workflow: &str) -> Value {
        match self.planner_runners.get(workflow).map(Vec::as_slice) {
            None | Some([]) => Value::from(cigen::schema::DEFAULT_PLANNER_RUNNER),
            Some([one]) => Value::from(one.as_str()),
            Some(many) => Value::Sequence(
                many.iter()
                    .map(|label| Value::from(label.as_str()))
                    .collect(),
            ),
        }
    }
}

fn install(schema: &CigenSchema, core_version: &str) -> Result<Install> {
    if !schema.cigen_install_job.is_empty() {
        return Ok(Install::Job(schema.cigen_install_job.clone()));
    }
    let is_version = cigen::plugin::install::is_release_version(core_version);
    if !is_version {
        bail!("The core sent `{core_version}` as its version, which can't name a cigen release");
    }
    Ok(Install::Release {
        version: core_version.to_string(),
    })
}
