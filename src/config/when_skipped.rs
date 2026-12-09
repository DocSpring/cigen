//! Checks a job's `when_skipped:` (#545). The stand-in runs only when the job skips, so it can
//! take nothing the job makes: on GitHub it waits for the planner alone, not for the job or its
//! needs, so it reads no `needs` context and downloads no artifact. A job that never skips never
//! runs its stand-in, which is almost certainly a mistake. CircleCI has no stand-in yet.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, Job};

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let Some(stand_in) = &job.when_skipped else {
            continue;
        };
        let workflow = job.workflow.as_deref().unwrap_or_default();
        let at = ["workflows", workflow, "jobs", id.as_str(), "when_skipped"];
        let error = |message: String, fix: &str| {
            ConfigError::new(ErrorCode::InvalidWhenSkipped, message)
                .at(&at)
                .suggest(fix.to_string())
        };
        if config
            .providers
            .iter()
            .any(|provider| provider == "circleci")
        {
            errors.push(error(
                format!("job `{id}` has `when_skipped:`, which only GitHub Actions supports so far, and this config generates for CircleCI"),
                "Remove `when_skipped:`, or generate this config for GitHub Actions only.",
            ));
        }
        if let Some(why) = never_skips(job) {
            errors.push(error(
                format!("job `{id}` has `when_skipped:`, but {why}, so it never skips and its stand-in never runs"),
                "Give the job `inputs` (and no `always_run`), or remove `when_skipped:`.",
            ));
        }
        if stand_in.steps.is_empty() {
            errors.push(error(
                format!("job `{id}`'s `when_skipped:` has no steps"),
                "List the steps that report in the job's place, or remove `when_skipped:`.",
            ));
        }
        let text = serde_json::to_string(&stand_in.steps).unwrap_or_default();
        if text.contains("needs.") || text.contains("needs[") || text.contains("toJSON(needs)") {
            errors.push(error(
                format!("job `{id}`'s `when_skipped:` reads the `needs` context, but its stand-in waits only for the planner: the job didn't run, and its needs may not have"),
                "Read nothing from `needs` in the stand-in: it runs in the job's place, before or without the jobs it needs.",
            ));
        }
        if text.contains("actions/download-artifact") {
            errors.push(error(
                format!("job `{id}`'s `when_skipped:` downloads artifacts, but the job didn't run, so there are none of its to download, and the stand-in waits for no other job"),
                "Remove the download from the stand-in.",
            ));
        }
    }
    errors
}

/// Why `job` never skips, if it never does for a reason the config shows.
fn never_skips(job: &Job) -> Option<&'static str> {
    if job.always_run {
        Some("it sets `always_run`")
    } else if job.inputs.is_empty() {
        Some("it has no `inputs`")
    } else {
        None
    }
}
