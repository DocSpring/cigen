//! The rules for command inputs (#242) that need the job: each `name` is unique in the job and
//! isn't one of its own `env:` keys, and no job that lists one runs on Windows, where the command
//! would need bash and CRLF output would hash differently. A single entry's own rules are checked
//! as it's read (`schema::CommandInput`).

pub mod env;

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, CommandInput, Job, RunnerOs};
use std::collections::BTreeMap;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        // A group that doesn't exist is reported where groups are checked.
        let Ok(commands) = config.command_inputs(&job.inputs) else {
            continue;
        };
        if commands.is_empty() {
            continue;
        }
        let workflow = job.workflow.as_deref().unwrap_or("ci");
        let at = ["workflows", workflow, "jobs", id.as_str(), "inputs"];
        let error = |message: String, suggestion: &str| {
            ConfigError::new(ErrorCode::InvalidValue, message)
                .at(&at)
                .suggest(suggestion.to_string())
        };
        let mut named: BTreeMap<&str, &CommandInput> = BTreeMap::new();
        for command in &commands {
            let Some(name) = command.name.as_deref() else {
                continue;
            };
            if let Some(other) = named.insert(name, command) {
                errors.push(error(
                    format!(
                        "job `{id}` has two command inputs named `{name}` (`{}` and `{}`)",
                        other.command, command.command
                    ),
                    "Give each command input of a job its own `name`.",
                ));
            }
            if job.env.contains_key(name) {
                errors.push(error(
                    format!(
                        "job `{id}`'s command input `{}` is named `{name}`, which the job's own \
                         `env:` sets too",
                        command.command
                    ),
                    "Rename the input or the `env:` key: the job's steps get the command's \
                     output under the input's name.",
                ));
            }
        }
        if let Some(provider) = windows(config, job) {
            errors.push(error(
                format!(
                    "job `{id}` runs on Windows ({provider}) and has a command input (`{}`): \
                     command inputs run in bash on Linux and macOS runners only",
                    commands[0].command
                ),
                "Move the command input to a job on Linux or macOS, or remove it.",
            ));
        }
    }
    errors
}

/// The provider on which `job` runs on Windows, if any does.
fn windows(config: &CigenConfig, job: &Job) -> Option<&'static str> {
    let github = config.providers.iter().any(|provider| provider == "github")
        && job
            .github_platforms(config.default_runs_on(job))
            .iter()
            .any(|platform| platform.is_some_and(|platform| platform.os == RunnerOs::Windows));
    if github {
        return Some("GitHub Actions");
    }
    let circleci = config
        .providers
        .iter()
        .any(|provider| provider == "circleci")
        && crate::skip_flow::on_circleci_windows(config, job);
    circleci.then_some("CircleCI")
}

#[cfg(test)]
mod tests;
