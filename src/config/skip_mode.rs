//! `skip:` on workflows and jobs. A workflow's `skip: planner` plans its jobs before any of them
//! starts (GitHub Actions only); a job's `skip: in_job` takes it out of that plan.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, SkipMode};

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let github = config.providers.iter().any(|provider| provider == "github");
    for (name, workflow) in &config.workflows {
        if workflow.skip == Some(SkipMode::Planner) && !github {
            errors.push(
                ConfigError::new(ErrorCode::NoPlanner, "`skip: planner` plans GitHub Actions workflows, and this config generates none")
                    .at(&["workflows", name, "skip"])
                    .suggest("Remove it, or add `github` to `provider`."),
            );
        }
    }
    for (id, job) in &config.jobs {
        let workflow_name = job.workflow.as_deref().unwrap_or_default();
        let planned = config
            .workflows
            .get(workflow_name)
            .is_some_and(|workflow| workflow.skip_mode() == SkipMode::Planner);
        if job.skip == Some(SkipMode::Planner) && !planned {
            errors.push(
                ConfigError::new(ErrorCode::NoPlanner, format!(
                    "job `{id}` says `skip: planner`, but its workflow `{workflow_name}` has no planner"
                ))
                .at(&["workflows", workflow_name, "jobs", id, "skip"])
                .suggest(format!(
                    "Set `skip: planner` on workflow `{workflow_name}`; a job's `skip` can only be `in_job`, to leave the plan."
                )),
            );
        }
    }
    errors
}
