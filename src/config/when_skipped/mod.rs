//! Checks a job's `when_skipped:` (#545). The stand-in runs only when the job skips, so it can
//! take nothing the job makes: on GitHub it waits for the planner alone, not for the job or its
//! needs, so it reads no `needs` context and downloads no artifact. A job that never skips never
//! runs its stand-in, which is almost certainly a mistake. CircleCI has no stand-in yet. The
//! checks read the commands the steps call and the job keys the stand-in takes too, in any case.

mod reads;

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
        let reads = reads::reads(config, job, &stand_in.steps);
        if reads::reads_needs(&reads.steps) || reads::reads_needs(&reads.job) {
            errors.push(error(
                format!("job `{id}`'s `when_skipped:` reads the `needs` context, in its steps, a command they call or the job keys it takes from the job (`env`, `if` and the rest), but its stand-in waits only for the planner: the job didn't run, and its needs may not have"),
                "Read nothing from `needs` in the stand-in or in those job keys: it runs in the job's place, before or without the jobs it needs.",
            ));
        }
        let foreign = reads::foreign_steps(&reads.steps, &reads.own_ids);
        if !foreign.is_empty() {
            errors.push(error(
                format!("job `{id}`'s `when_skipped:` reads `steps.{}`, which no stand-in step sets: the job's own steps didn't run", foreign.join("`, `steps.")),
                "Read only the outputs of the stand-in's own steps (give the step an `id`).",
            ));
        }
        if reads::downloads(&reads.steps) {
            errors.push(error(
                format!("job `{id}`'s `when_skipped:` downloads artifacts, but the job didn't run, so there are none of its to download, and the stand-in waits for no other job"),
                "Remove the download from the stand-in.",
            ));
        }
        if reads::local_action(&reads.steps) {
            errors.push(error(
                format!("job `{id}`'s `when_skipped:` uses a local action, whose steps cigen can't check for what the stand-in can't read"),
                "Write the action's steps into `when_skipped:`, or into a command it calls.",
            ));
        }
    }
    errors
}

/// A job's step lists, each with its path under the job: its own `steps`, and its stand-in's
/// (`when_skipped.steps`), which the step checks hold to the same rules (#585).
pub(super) fn step_lists(job: &Job) -> Vec<(&'static [&'static str], &[crate::schema::Step])> {
    let mut lists: Vec<(&'static [&'static str], &[crate::schema::Step])> =
        vec![(&["steps"], &job.steps)];
    if let Some(stand_in) = &job.when_skipped {
        lists.push((&["when_skipped", "steps"], &stand_in.steps));
    }
    lists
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
