//! A job's `artifacts:` names the outputs its dependents use. A pass and its outputs are kept
//! in one store entry (DIRECTION.md, "Restoring a skipped producer's outputs"), so the outputs
//! expire with the pass: `retention` can't change that. A `pass_store` keeps passes apart from
//! the outputs, and nothing checks yet that each pass expires no later than its outputs. A
//! matrix job's instances would share the outputs' paths, which isn't built yet.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        if job.artifacts.is_empty() {
            continue;
        }
        let workflow = job.workflow.as_deref().unwrap_or_default();
        let at = ["workflows", workflow, "jobs", id, "artifacts"];
        for (index, artifact) in job.artifacts.iter().enumerate() {
            if artifact.retention.is_none() {
                continue;
            }
            let index = index.to_string();
            let mut path = at.to_vec();
            path.extend([index.as_str(), "retention"]);
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidArtifacts,
                    format!(
                        "job `{id}` gives `{}` a `retention`, but its outputs are kept with its pass and expire with it",
                        artifact.path
                    ),
                )
                .at(&path)
                .suggest("Remove `retention`: an output lasts as long as the job's pass."),
            );
        }
        if config.pass_store.is_some() {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidArtifacts,
                    format!(
                        "job `{id}` has `artifacts:`, but `pass_store` keeps its passes apart from them, and cigen can't yet check a pass expires no later than its outputs"
                    ),
                )
                .at(&at)
                .suggest(format!(
                    "Remove `pass_store` to keep each pass in the provider's cache with its outputs, or remove `artifacts:` from `{id}`."
                )),
            );
        }
        let strategy = job
            .github
            .as_ref()
            .is_some_and(|block| block.contains_key("strategy"));
        if job.matrix.is_some() || strategy {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidArtifacts,
                    format!("job `{id}` is a matrix job, and cigen can't restore a matrix job's `artifacts:` yet"),
                )
                .at(&at)
                .suggest(format!(
                    "Remove `artifacts:` from `{id}`: the jobs that need it then run it whenever they run."
                )),
            );
        }
    }
    errors
}
