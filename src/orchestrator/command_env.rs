//! A command input with `name:` reaches the job's steps through its hash step (#242), so a job
//! with no skip flow, which has no hash step, would never get the variable, and its steps would
//! read it empty or unset without a word. Refused, naming the job and why it has no skip flow.
//! No config valid before command inputs is touched: `name:` is new with them.

use crate::config::{ConfigError, ConfigErrors, ErrorCode};
use crate::schema::CigenConfig;
use crate::skip_flow::SkipFlows;
use std::collections::BTreeMap;

/// Refuses each job of the expanded `config` (one job per instance, modules expanded for
/// `provider`) that has a named command input and no skip flow on `provider`.
pub fn check(config: &CigenConfig, provider: &str) -> anyhow::Result<()> {
    let errors = errors(config, provider);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ConfigErrors(errors).into())
    }
}

/// [`check`]'s refusals, one per job (a `matrix:` job's instances share one).
pub fn errors(config: &CigenConfig, provider: &str) -> Vec<ConfigError> {
    let skip_flows = SkipFlows::new(config);
    let mut errors = BTreeMap::new();
    for (id, job) in &config.jobs {
        let Ok(commands) = config.command_inputs(&job.inputs) else {
            continue;
        };
        let Some(name) = commands.iter().find_map(|command| command.name.as_deref()) else {
            continue;
        };
        let Err(reason) = skip_flows.of(id, provider) else {
            continue;
        };
        let config_id = job.config_id.as_deref().unwrap_or(id);
        let message = format!(
            "job `{config_id}` has a command input with `name: {name}`, but it always runs on \
             {provider} ({reason}), so it has no hash step to set `{name}`, and its steps would \
             never get it"
        );
        let error = ConfigError::new(ErrorCode::InvalidValue, message)
            .at(&[
                "workflows",
                job.workflow.as_deref().unwrap_or_default(),
                "jobs",
                config_id,
                "inputs",
            ])
            .suggest(format!(
                "Remove `name: {name}` and have the job's steps run the command themselves, or \
                 let the job skip (it always runs because {reason})."
            ));
        errors.entry(config_id.to_string()).or_insert(error);
    }
    errors.into_values().collect()
}
