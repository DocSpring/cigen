//! The config checks for a GitHub job's `github:` block that need the rest of the job: a job
//! that calls a reusable workflow, and a container whose image differs from `image:`.

use crate::config::{ConfigError, ErrorCode};

use super::job::Job;

/// Whether `job` calls a reusable workflow: its `github:` block has `uses:`. Such a job runs no
/// steps of its own, and cigen doesn't hash the workflow it calls.
pub fn is_reusable_caller(job: &Job) -> bool {
    job.github
        .as_ref()
        .is_some_and(|block| block.contains_key("uses"))
}

/// The keys GitHub allows on a job that calls a reusable workflow, besides `uses`
/// ("Supported keywords for jobs that call a reusable workflow" in GitHub's docs).
const REUSABLE_CALLER_KEYS: &[&str] = &[
    "name",
    "uses",
    "with",
    "secrets",
    "strategy",
    "needs",
    "if",
    "concurrency",
    "permissions",
    "cache-mode",
];

/// A job whose `github:` block has `uses:` calls a reusable workflow: it runs no steps of its
/// own, so it can't have anything only a job with steps has.
pub(super) fn reusable_caller_errors(job_id: &str, job: &Job) -> Vec<ConfigError> {
    let Some(block) = job.github.as_ref().filter(|_| is_reusable_caller(job)) else {
        return Vec::new();
    };
    let workflow = job.workflow.as_deref().unwrap_or_default();
    let cigen_keys = [
        ("steps", !job.steps.is_empty()),
        ("inputs", !job.inputs.is_empty()),
        ("image", job.image != super::job::default_image()),
        ("services", !job.services.is_empty()),
        ("env", !job.env.is_empty()),
        ("checkout", job.checkout.is_some()),
        ("modules", !job.modules.is_empty()),
        ("artifacts", !job.artifacts.is_empty()),
        ("skip", job.skip.is_some()),
    ];
    let mut errors: Vec<ConfigError> = cigen_keys
        .iter()
        .filter(|(_, set)| *set)
        .map(|(key, _)| {
            ConfigError::new(
                ErrorCode::ReusableCaller,
                format!("job `{job_id}` calls a reusable workflow (`github: {{ uses }}`), so it can't have `{key}`"),
            )
            .at(&["workflows", workflow, "jobs", job_id, key])
            .suggest("A job that calls a reusable workflow runs no steps of its own and never skips: put the steps, inputs and the rest in the reusable workflow, or drop `uses:`.")
        })
        .collect();
    for key in block.keys().filter_map(|key| key.as_str()) {
        if !REUSABLE_CALLER_KEYS.contains(&key) {
            errors.push(
                ConfigError::new(
                    ErrorCode::ReusableCaller,
                    format!("job `{job_id}` calls a reusable workflow, and GitHub doesn't allow `{key}` on such a job"),
                )
                .at(&["workflows", workflow, "jobs", job_id, "github", key])
                .suggest(format!("Its `github:` block may have only {}.", REUSABLE_CALLER_KEYS.iter().map(|key| format!("`{key}`")).collect::<Vec<_>>().join(", "))),
            );
        }
    }
    errors
}

/// A job whose `image:` is a container image and whose `github: { container }` names another:
/// GitHub can run it in only one.
pub(super) fn container_image_conflict(job_id: &str, job: &Job) -> Option<ConfigError> {
    if !super::is_container_image(&job.image) {
        return None;
    }
    let container = job.github.as_ref()?.get("container")?;
    let image = match container {
        serde_yaml::Value::String(image) => image,
        serde_yaml::Value::Mapping(container) => container.get("image")?.as_str()?,
        _ => return None,
    };
    if *image == job.image {
        return None;
    }
    let workflow = job.workflow.as_deref().unwrap_or_default();
    Some(
        ConfigError::new(
            ErrorCode::InvalidValue,
            format!(
                "job `{job_id}` has `image: {}` and `github: {{ container: {{ image: {image} }} }}`, two different images",
                job.image
            ),
        )
        .at(&["workflows", workflow, "jobs", job_id, "github", "container"])
        .suggest("Keep one: drop the container's `image` to run in `image:` with the container's other options, or make them the same image."),
    )
}
