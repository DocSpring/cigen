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

/// The keys GitHub allows on a job that runs steps: the `jobs.<job_id>.*` keywords in GitHub's
/// "Workflow syntax for GitHub Actions" reference
/// (<https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax>),
/// less `uses`, `with` and `secrets`, which only a job that calls a reusable workflow takes.
const STEPS_JOB_KEYS: &[&str] = &[
    "name",
    "permissions",
    "needs",
    "if",
    "runs-on",
    "snapshot",
    "environment",
    "concurrency",
    "outputs",
    "env",
    "defaults",
    "steps",
    "timeout-minutes",
    "strategy",
    "continue-on-error",
    "container",
    "services",
    "cache-mode",
];

/// cigen's own job keys GitHub has no key for: one of these in `github:` is in the wrong block.
const CIGEN_JOB_KEYS: &[&str] = &[
    "after",
    "after_all",
    "always_run",
    "artifacts",
    "checkout",
    "extends",
    "gates",
    "image",
    "image_output",
    "inputs",
    "label_env",
    "local_clone",
    "matrix",
    "modules",
    "run_if_flag",
    "runner_speedups",
    "skip",
    "strict_inputs",
    "toolchains",
    "triggers",
    "changed_from_main",
    "trust_inputs",
    "when_skipped",
];

/// Each key in a steps job's `github:` block GitHub doesn't allow on a job (#536). cigen passes
/// the block through as written, but GitHub refuses a workflow file with an unknown job key,
/// so every job in it fails at once: this is an error with its fix, not configuration to keep.
pub(super) fn unknown_github_keys(job_id: &str, job: &Job) -> Vec<ConfigError> {
    let Some(block) = job.github.as_ref().filter(|_| !is_reusable_caller(job)) else {
        return Vec::new();
    };
    let workflow = job.workflow.as_deref().unwrap_or_default();
    block
        .keys()
        .filter_map(|key| key.as_str())
        .filter(|key| !STEPS_JOB_KEYS.contains(key))
        .map(|key| {
            let suggestion = if CIGEN_JOB_KEYS.contains(&key) {
                format!("`{key}` is a cigen job key: move it out of `github:`, to the job itself.")
            } else if ["with", "secrets"].contains(&key) {
                format!("Only a job that calls a reusable workflow (`github: {{ uses }}`) takes `{key}`.")
            } else {
                format!(
                    "A job's `github:` block may have only {}. If GitHub has added `{key}` since, open \
                     an issue on cigen (https://github.com/DocSpring/cigen/issues).",
                    STEPS_JOB_KEYS.iter().map(|key| format!("`{key}`")).collect::<Vec<_>>().join(", ")
                )
            };
            ConfigError::new(
                ErrorCode::UnknownGithubJobKey,
                format!("job `{job_id}` has `{key}` in its `github:` block, which GitHub doesn't allow on a job, so it would refuse the whole workflow"),
            )
            .at(&["workflows", workflow, "jobs", job_id, "github", key])
            .suggest(suggestion)
        })
        .collect()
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

/// A `needs` in a job's `github:` block that names a job cigen adds (`cigen_gate_<workflow>`,
/// `cigen_plan`, `cigen_install`): every job name starting with `cigen_` is cigen's own. The
/// block is passed through, so `generate` would write it, and the gate needs every job, so
/// GitHub refuses the whole workflow for the cycle (#578). The job-level `needs` refuses such
/// a name as no job; this is the same refusal for the form that went around it.
pub(super) fn generated_needs(job_id: &str, job: &Job) -> Vec<ConfigError> {
    let Some(needs) = job.github.as_ref().and_then(|block| block.get("needs")) else {
        return Vec::new();
    };
    let names: Vec<&str> = match needs {
        serde_yaml::Value::String(name) => vec![name.as_str()],
        serde_yaml::Value::Sequence(items) => {
            items.iter().filter_map(|item| item.as_str()).collect()
        }
        _ => Vec::new(),
    };
    let workflow = job.workflow.as_deref().unwrap_or_default();
    (names.into_iter())
        .filter(|name| name.starts_with("cigen_"))
        .map(|name| {
            let suggestion = if name.starts_with("cigen_gate") {
                format!(
                    "The gate needs every job, `{job_id}` included, so this is a cycle GitHub refuses. To run \
                     something after the whole workflow passes, require `{name}` in branch protection, or give \
                     the job that follows it `after:` or `needs:` on the jobs it waits for."
                )
            } else {
                format!(
                    "Names starting with `cigen_` are the jobs cigen adds, which wait for or run around \
                     `{job_id}` themselves. Take `{name}` out of `github: {{ needs }}`, and put the jobs \
                     `{job_id}` waits for in its own `needs:` or `after:`."
                )
            };
            ConfigError::new(
                ErrorCode::UnknownNeed,
                format!(
                    "job `{job_id}` has `{name}` in its `github: {{ needs }}`, a job cigen adds, which isn't a job of the config"
                ),
            )
            .at(&["workflows", workflow, "jobs", job_id, "github", "needs"])
            .suggest(suggestion)
        })
        .collect()
}
