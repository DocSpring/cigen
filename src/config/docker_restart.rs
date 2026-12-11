//! A warning for a job with service containers whose steps restart Docker (#704). On a
//! GitHub-hosted runner Docker runs without `live-restore`, so stopping it stops every container,
//! and GitHub starts service containers before the first step with no restart policy: they stay
//! stopped, and the job can't reach its database. The runner-speedup action
//! `lockyer-labs/github-actions-hacks` restarts Docker by default (its `docker` input), and its
//! `/docker` sub-action always does.

use crate::schema::{CigenConfig, Step};
use serde_yaml::Value;
use std::collections::BTreeSet;
use std::path::Path;

pub const CODE: &str = "docker_restart_stops_services";

/// The action that restarts Docker unless its `docker` input is `false`.
const ALL_IN_ONE: &str = "lockyer-labs/github-actions-hacks";
/// Its sub-action that always restarts Docker.
const DOCKER_ONLY: &str = "lockyer-labs/github-actions-hacks/docker";

/// One warning per step that restarts Docker in a job with services (its own `services:` or a
/// module's), in the job's steps or a command it uses.
pub fn warnings(config: &CigenConfig, project_root: &Path) -> Vec<String> {
    let mut warnings = Vec::new();
    for (id, job) in &config.jobs {
        let mut services: BTreeSet<String> = job.services.iter().cloned().collect();
        if !job.modules.is_empty()
            && let Ok(modules) = crate::modules::for_job(config, id, project_root)
        {
            services.extend(modules.services);
        }
        if services.is_empty() {
            continue;
        }
        let used = crate::inputs::commands_used(config, job).unwrap_or_default();
        let command_steps = used.iter().flat_map(|name| &config.commands[name].steps);
        for step in job.steps.iter().chain(command_steps) {
            let Some(uses) = restarts_docker(step) else {
                continue;
            };
            warnings.push(format!(
                "job `{id}` has service containers ({}), and its step `uses: {uses}` restarts \
                 Docker, which stops them: GitHub started them before the first step, and nothing \
                 starts them again. Set `docker: false` on the step (with the all-in-one action), \
                 or start the database in a step after it instead of as a service.",
                services
                    .iter()
                    .map(|name| format!("`{name}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    warnings
}

/// The `uses:` of `step` if it restarts Docker.
fn restarts_docker(step: &Step) -> Option<&str> {
    let Step::Uses(step) = step else {
        return None;
    };
    let action = step.uses.split('@').next()?.trim().to_ascii_lowercase();
    let restarts = match action.as_str() {
        DOCKER_ONLY => true,
        ALL_IN_ONE => !is_false(step.with.get("docker")),
        _ => false,
    };
    restarts.then_some(step.uses.as_str())
}

/// Whether an input is set to `false`: the boolean, or the string GitHub passes it as. Anything
/// else (unset, `true`, an expression) may restart Docker.
fn is_false(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(value)) => !value,
        Some(Value::String(text)) => text.trim() == "false",
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::restarts_docker;
    use crate::schema::Step;

    fn step(yaml: &str) -> Step {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn only_a_step_that_restarts_docker_counts() {
        let sha = "f84aa28deec7c0c75ebd8261cb7683f70680b9b6";
        for (yaml, restarts) in [
            (
                format!("uses: lockyer-labs/github-actions-hacks@{sha}"),
                true,
            ),
            (
                format!("uses: Lockyer-Labs/GitHub-Actions-Hacks@{sha}"),
                true,
            ),
            (
                format!("uses: lockyer-labs/github-actions-hacks/docker@{sha}"),
                true,
            ),
            (
                format!("uses: lockyer-labs/github-actions-hacks@{sha}\nwith: {{ docker: true }}"),
                true,
            ),
            (
                format!(
                    "uses: lockyer-labs/github-actions-hacks@{sha}\nwith: {{ docker: '${{{{ inputs.x }}}}' }}"
                ),
                true,
            ),
            (
                format!("uses: lockyer-labs/github-actions-hacks@{sha}\nwith: {{ docker: false }}"),
                false,
            ),
            (
                format!(
                    "uses: lockyer-labs/github-actions-hacks@{sha}\nwith: {{ docker: 'false' }}"
                ),
                false,
            ),
            (
                format!("uses: lockyer-labs/github-actions-hacks/apt@{sha}"),
                false,
            ),
            (
                format!("uses: lockyer-labs/github-actions-hacks/git@{sha}"),
                false,
            ),
            (format!("uses: actions/checkout@{sha}"), false),
            ("run: sudo systemctl restart docker".to_string(), false),
        ] {
            assert_eq!(restarts_docker(&step(&yaml)).is_some(), restarts, "{yaml}");
        }
    }
}
