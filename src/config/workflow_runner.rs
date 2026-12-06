//! A workflow's `runs_on`: the runner of each of its jobs that names none of its own
//! (`CigenConfig::default_runs_on`). Only GitHub Actions has it, and it names runners, not
//! container images: a job's container is its own `image:`. GitHub runs containers only on
//! Linux, so a runner cigen can tell is macOS or Windows can't take a container job.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, RunnerOs, runner_platforms};

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let github = config.providers.iter().any(|provider| provider == "github");
    let mut errors = Vec::new();
    for (name, workflow) in &config.workflows {
        let Some(runs_on) = &workflow.runs_on else {
            continue;
        };
        let at = ["workflows", name.as_str(), "runs_on"];
        if !github {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidWorkflowRunner,
                    format!("workflow `{name}` sets `runs_on`, which only GitHub Actions uses"),
                )
                .at(&at)
                .suggest("Remove `runs_on`, or add `github` to `provider`."),
            );
        }
        if let Some(label) = runs_on.0.iter().find(|label| {
            let label = label.trim();
            !label.starts_with("${{") && label.contains([':', '/'])
        }) {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidWorkflowRunner,
                    format!(
                        "`{}` looks like a container image, not a runner label: `runs_on` chooses the runner its jobs run on",
                        label.trim()
                    ),
                )
                .at(&at)
                .suggest("Name a runner label (`ubuntu-24.04-arm`, a larger or self-hosted runner's labels), and give each job its container with `image:`."),
            );
        }
        let os = runner_platforms(Some(&runs_on.to_yaml()), "", false, None)
            .first()
            .copied()
            .flatten()
            .map(|platform| platform.os);
        if let Some(os @ (RunnerOs::MacOs | RunnerOs::Windows)) = os {
            let containers: Vec<String> = config
                .jobs
                .iter()
                .filter(|(_, job)| {
                    config.default_runs_on(job).is_some() && job.runs_in_github_container()
                })
                .filter(|(_, job)| job.workflow.as_deref().unwrap_or("ci") == name)
                .map(|(id, _)| format!("`{id}`"))
                .collect();
            if !containers.is_empty() {
                errors.push(
                    ConfigError::new(
                        ErrorCode::InvalidWorkflowRunner,
                        format!(
                            "workflow `{name}`'s `runs_on` is a {} runner, and {} would run in a container on it: GitHub runs containers only on Linux",
                            os.name(),
                            containers.join(", ")
                        ),
                    )
                    .at(&at)
                    .suggest("Give each of those jobs a Linux runner of its own (`runs-on` in its `github:` block), or drop its container image."),
                );
            }
        }
    }
    errors
}
