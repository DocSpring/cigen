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

/// One warning per step that restarts Docker in a job with services (its own `services:`, a
/// module's, or the `github:` block's), in the job's steps or a command it uses.
pub fn warnings(config: &CigenConfig, project_root: &Path) -> Vec<String> {
    let mut warnings = Vec::new();
    for (id, job) in &config.jobs {
        let mut services: BTreeSet<String> = job.services.iter().cloned().collect();
        if !job.modules.is_empty()
            && let Ok(modules) = crate::modules::for_job(config, id, project_root)
        {
            services.extend(modules.services);
        }
        let passed_on = (job.github.as_ref())
            .and_then(|github| github.get("services"))
            .and_then(Value::as_mapping);
        services.extend(passed_on.into_iter().flat_map(|services| {
            services
                .keys()
                .filter_map(|key| key.as_str().map(str::to_string))
        }));
        if services.is_empty() {
            continue;
        }
        let used = crate::inputs::commands_used(config, job).unwrap_or_default();
        let own = job.steps.iter().map(|step| (None, step));
        let in_commands = used.iter().flat_map(|name| {
            (config.commands[name].steps.iter()).map(move |step| (Some(name.as_str()), step))
        });
        for (command, step) in own.chain(in_commands) {
            let Some(uses) = restarts_docker(step) else {
                continue;
            };
            let place = match command {
                Some(command) => format!("the step `uses: {uses}` in its command `{command}`"),
                None => format!("its step `uses: {uses}`"),
            };
            warnings.push(format!(
                "job `{id}` has service containers ({}), and {place} restarts Docker, which stops \
                 them: GitHub started them before the first step, and nothing starts them again. \
                 Set `docker: false` on the step (with the all-in-one action), or start the \
                 database in a step after it instead of as a service.",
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
        ALL_IN_ONE => may_be_true(step.with.get("docker")),
        _ => false,
    };
    restarts.then_some(step.uses.as_str())
}

/// Whether the all-in-one action's `docker` input may turn the restart on. The action restarts
/// Docker only `if: inputs.docker == 'true'`, and GitHub's `==` ignores case, so it's on when
/// the input is unset (its default is `true`) or `true` in any case, and off for any other
/// value (`false`, `no`, `0`). An expression cigen can't evaluate may be `true`; a literal
/// (`${{ false }}`, `${{ 'true' }}`) is read as its value.
fn may_be_true(value: Option<&Value>) -> bool {
    let text = match value {
        None | Some(Value::Null) => return true,
        Some(Value::Bool(value)) => return *value,
        Some(Value::String(text)) => text.trim(),
        Some(Value::Number(_)) => return false,
        Some(_) => return true,
    };
    let Some(inner) = (text.strip_prefix("${{"))
        .and_then(|rest| rest.strip_suffix("}}"))
        .filter(|inner| !inner.contains("${{") && !inner.contains("}}"))
    else {
        // Text with an expression inside may come out as anything; plain text is compared.
        return text.contains("${{") || text.eq_ignore_ascii_case("true");
    };
    let inner = inner.trim();
    let literal = inner
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .filter(|quoted| !quoted.contains('\''));
    match literal {
        Some(quoted) => quoted.trim().eq_ignore_ascii_case("true"),
        None if inner.eq_ignore_ascii_case("false") => false,
        None if inner.eq_ignore_ascii_case("true") => true,
        None if inner.parse::<f64>().is_ok() => false,
        // A context, a function or an operator: its value is known only when the job runs.
        None => true,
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

    /// The action restarts Docker only when `inputs.docker == 'true'`, ignoring case.
    #[test]
    fn the_docker_input_is_read_as_github_compares_it() {
        for (value, on) in [
            ("~", true),
            ("true", true),
            ("'TRUE'", true),
            ("' True '", true),
            ("'${{ true }}'", true),
            ("\"${{ 'True' }}\"", true),
            ("'${{ inputs.docker }}'", true),
            ("'${{ github.event_name == ''push'' }}'", true),
            ("'x-${{ inputs.a }}'", true),
            ("false", false),
            ("'False'", false),
            ("'FALSE'", false),
            ("'no'", false),
            ("0", false),
            ("'0'", false),
            ("'${{ false }}'", false),
            ("\"${{ 'false' }}\"", false),
            ("'${{ 0 }}'", false),
        ] {
            let value: serde_yaml::Value = serde_yaml::from_str(value).unwrap();
            assert_eq!(super::may_be_true(Some(&value)), on, "{value:?}");
        }
        assert!(super::may_be_true(None));
    }
}
