//! What every job and workflow in one generation shares: the config's commands, its service
//! definitions and the top-level `github:` block.
use anyhow::{Context as _, Result, bail};
use cigen::plugin::config_file::config_flag;
use cigen::plugin::protocol::{CigenSchema, CommandDefinition};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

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
}

impl<'a> Context<'a> {
    pub(crate) fn from_schema(schema: &'a CigenSchema) -> Result<Self> {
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
        })
    }
}
