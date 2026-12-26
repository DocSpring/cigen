//! Which builder runs a Docker build (#894). Only BuildKit reads a Dockerfile's own ignore file
//! (`<Dockerfile>.dockerignore`); the legacy builder reads the context's `.dockerignore` alone.
//! The legacy builder is `docker build`'s default before Docker 23, and wherever
//! `DOCKER_BUILDKIT=0` is set, so a plain `docker build` may run on either.
//!
//! A build is certainly BuildKit when it's `docker buildx build` or the
//! `docker/build-push-action` action, when `DOCKER_BUILDKIT=1` is written before its command, or
//! when the step's or the job's `env` sets `DOCKER_BUILDKIT` to `1` and no other value of it
//! appears anywhere in the job (`export DOCKER_BUILDKIT=0` in another step, a variable).

use crate::schema::{CigenConfig, Job};
use std::collections::BTreeSet;

/// What the job's own text says about `DOCKER_BUILDKIT`.
#[derive(Debug, Default, Clone)]
pub(in crate::inputs) struct JobBuilder {
    /// The job's `env` (or a GitHub `env:` block it gets) sets it to `1`.
    sets_buildkit: bool,
    /// Its name appears somewhere in the job with another value, or none cigen can read.
    other_value: bool,
}

/// Whether a value turns BuildKit on, as written: `1` or `true`.
pub(super) fn is_on(value: &str) -> bool {
    matches!(value.trim().trim_matches(['"', '\'']), "1" | "true")
}

impl JobBuilder {
    pub(in crate::inputs) fn of(
        config: &CigenConfig,
        job: &Job,
        commands: &BTreeSet<String>,
    ) -> Self {
        let sets_buildkit = (crate::modules::job_env(config, job).into_iter())
            .rfind(|(name, _)| *name == "DOCKER_BUILDKIT")
            .is_some_and(|(_, value)| is_on(value));
        let mut texts = vec![serde_json::to_string(job).unwrap_or_default()];
        texts.extend(
            (commands.iter())
                .filter_map(|name| config.commands.get(name))
                .map(|command| serde_json::to_string(&command.steps).unwrap_or_default()),
        );
        texts.extend(
            [
                config.github.as_ref(),
                (job.workflow.as_ref())
                    .and_then(|name| config.workflows.get(name))
                    .and_then(|workflow| workflow.github.as_ref()),
            ]
            .into_iter()
            .flatten()
            .map(|block| serde_json::to_string(block).unwrap_or_default()),
        );
        let other_value = texts.iter().any(|text| other_value_in(text));
        JobBuilder {
            sets_buildkit,
            other_value,
        }
    }

    /// Whether a build is certainly BuildKit: its command says so (`buildx`, an assignment
    /// before it), or the step's or the job's `env` does and nothing in the job says otherwise.
    pub(super) fn certain(&self, command_says: bool, step_text: &str) -> bool {
        command_says || ((self.sets_buildkit || step_sets_buildkit(step_text)) && !self.other_value)
    }
}

/// Whether the step's `env` (GitHub) or its `run`'s `environment` (CircleCI) sets
/// `DOCKER_BUILDKIT` to `1`.
fn step_sets_buildkit(step_text: &str) -> bool {
    let Ok(step) = serde_json::from_str::<serde_json::Value>(step_text) else {
        return false;
    };
    [
        step.get("env"),
        step.get("run").and_then(|run| run.get("environment")),
    ]
    .into_iter()
    .flatten()
    .filter_map(|env| env.get("DOCKER_BUILDKIT"))
    .any(|value| match value {
        serde_json::Value::String(text) => is_on(text),
        serde_json::Value::Number(number) => number.as_u64() == Some(1),
        serde_json::Value::Bool(on) => *on,
        _ => false,
    })
}

/// Whether `text` (a job as JSON) names `DOCKER_BUILDKIT` with a value other than `1` or `true`:
/// after the name, past quotes, `:`, `=`, spaces and escapes, the next word.
fn other_value_in(text: &str) -> bool {
    text.match_indices("DOCKER_BUILDKIT").any(|(at, name)| {
        let rest = &text[at + name.len()..];
        let rest = rest.trim_start_matches(['"', '\'', ':', '=', ' ', '\\']);
        let value: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        !matches!(value.as_str(), "1" | "true")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_value_anywhere_is_found() {
        assert!(!other_value_in(r#"{"env":{"DOCKER_BUILDKIT":"1"}}"#));
        assert!(!other_value_in(r#"{"env":{"DOCKER_BUILDKIT":1}}"#));
        assert!(!other_value_in(
            r#"{"run":"DOCKER_BUILDKIT=1 docker build ."}"#
        ));
        assert!(other_value_in(
            r#"{"run":"export DOCKER_BUILDKIT=0\ndocker build ."}"#
        ));
        assert!(other_value_in(r#"{"run":"export DOCKER_BUILDKIT=$X"}"#));
        assert!(other_value_in(
            r#"{"run":"unset DOCKER_BUILDKIT\ndocker build ."}"#
        ));
        assert!(other_value_in(r#"{"env":{"DOCKER_BUILDKIT":"false"}}"#));
    }

    #[test]
    fn a_steps_env_is_read() {
        assert!(step_sets_buildkit(
            r#"{"run":"docker build .","env":{"DOCKER_BUILDKIT":"1"}}"#
        ));
        assert!(step_sets_buildkit(
            r#"{"run":{"command":"docker build .","environment":{"DOCKER_BUILDKIT":1}}}"#
        ));
        assert!(!step_sets_buildkit(r#"{"run":"docker build ."}"#));
        assert!(!step_sets_buildkit(
            r#"{"run":"docker build .","env":{"DOCKER_BUILDKIT":"0"}}"#
        ));
    }

    #[test]
    fn the_job_setting_counts_only_when_nothing_says_otherwise() {
        let on = JobBuilder {
            sets_buildkit: true,
            other_value: false,
        };
        assert!(on.certain(false, "{}"));
        let undone = JobBuilder {
            sets_buildkit: true,
            other_value: true,
        };
        assert!(!undone.certain(false, "{}"));
        assert!(
            undone.certain(true, "{}"),
            "buildx is BuildKit whatever the variable"
        );
        assert!(!JobBuilder::default().certain(false, "{}"));
    }
}
