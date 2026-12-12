//! The workflows the GitHub provider generates, as the local plan reads them.

use crate::plugin::protocol::JobDefinition;
use crate::schema::CigenConfig;
use anyhow::Result;
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// The GitHub provider's jobs, one per matrix instance with its modules expanded, by workflow
/// (`ci` when a job names none), each workflow's jobs sorted by name: what the provider renders.
pub fn github_workflows(
    config: &CigenConfig,
    config_file: &str,
    project_root: &Path,
) -> Result<BTreeMap<String, Vec<JobDefinition>>> {
    let mut config = config.clone();
    crate::orchestrator::expand_instances(&mut config)?;
    crate::modules::expand_jobs(&mut config, "github", project_root)?;
    crate::orchestrator::after_checks::check(&config, "github")?;
    let schema = crate::orchestrator::config_to_proto(&config, "github", config_file);
    let mut workflows: BTreeMap<String, Vec<JobDefinition>> = BTreeMap::new();
    for mut job in schema.jobs {
        // The needs it may restore the outputs of while the plan skips them, as `generate` sends.
        job.restores =
            crate::orchestrator::after_checks::restored_needs(&config, "github", &job.id);
        let workflow = if job.workflow.is_empty() {
            "ci".to_string()
        } else {
            job.workflow.clone()
        };
        workflows.entry(workflow).or_default().push(job);
    }
    for jobs in workflows.values_mut() {
        jobs.sort_by(|a, b| a.id.cmp(&b.id));
    }
    Ok(workflows)
}

/// Whether `workflow` runs only on a schedule: its `on:` (the workflow's `github:` block's, else
/// the top-level `github:` block's) names `schedule` and nothing else. A scheduled run runs every
/// job.
pub fn only_scheduled(config: &CigenConfig, workflow: &str) -> bool {
    let on = config
        .workflows
        .get(workflow)
        .and_then(|settings| settings.provider_block("github"))
        .and_then(|block| block.get("on"))
        .or_else(|| config.github.as_ref()?.get("on"));
    let is_schedule = |value: &Value| value.as_str() == Some("schedule");
    match on {
        Some(Value::String(event)) => event == "schedule",
        Some(Value::Sequence(events)) => !events.is_empty() && events.iter().all(is_schedule),
        Some(Value::Mapping(events)) => !events.is_empty() && events.keys().all(is_schedule),
        _ => false,
    }
}
