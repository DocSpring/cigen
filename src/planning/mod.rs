//! Which jobs of a GitHub workflow the planner (`skip: planner`) plans, and why it leaves out
//! the others. The GitHub provider generates the planner from this, and `cigen plan` run
//! locally reads the same answer, so the two never disagree.

pub mod condition;
pub mod local;

use crate::plugin::protocol::JobDefinition;
use anyhow::{Result, bail};

/// Job `id`'s pass key, `cigen/<scheme>/<generation>/<job>/<hash>`, where the planner looks
/// its pass up and records it. The hash covers the job's runner, so the key needs no OS part.
pub fn pass_key(id: &str, hash: &str) -> String {
    format!("cigen/1/0/{id}/{hash}")
}

/// The reason given for a job that runs GitHub's own matrix (`strategy`).
pub const GITHUB_MATRIX: &str = "it runs GitHub's own matrix, so each entry checks its own pass";

/// The reason given for a job whose own `if` calls `failure()`, `always()` or `cancelled()`.
pub const SELF_DECIDED: &str =
    "its `if` calls `failure()`, `always()` or `cancelled()`, so it decides itself when it runs";

/// The workflow's `cigen_install` job (by the name it's generated as), which builds the cigen
/// its other jobs use, if it has one. `install` is the config id `cigen_install` names, or
/// None when jobs install a release.
pub fn install_job<'a>(
    jobs: &'a [JobDefinition],
    install: Option<&str>,
) -> Result<Option<&'a str>> {
    // `cigen_install` names the job's config id (`tools/build`); the workflow uses the name it's
    // generated as (`build`).
    let Some(id) = install else {
        return Ok(None);
    };
    if let Some(job) = jobs.iter().find(|job| job.config_id == id) {
        return Ok(Some(job.id.as_str()));
    }
    if let Some(job) = jobs.iter().find(|job| !job.source_files.is_empty()) {
        bail!(
            "job '{}' needs cigen to check its inputs, but the `cigen_install` job '{id}' is in another workflow. Jobs take cigen from the install job in their own workflow.",
            job.id
        );
    }
    Ok(None)
}

/// Why the planner leaves a job out, or `None` if it plans it.
pub fn unplanned_reason(
    job: &JobDefinition,
    install_job: Option<&str>,
) -> Result<Option<&'static str>> {
    let own = condition::configured_condition(job)?;
    Ok(if install_job == Some(job.id.as_str()) {
        Some("it builds the cigen the planner runs")
    } else if own.as_deref().is_some_and(condition::decides_itself) {
        // Before the other reasons: such a job mustn't run its needs for them, as a job the
        // planner always runs would (a notify job with `if: failure()` would run every job).
        Some(SELF_DECIDED)
    } else if job.skip_mode != "planner" {
        Some("`skip: in_job`")
    } else if !job.skip_flow {
        Some("it has no inputs to check")
    } else if job.extra.contains_key("strategy") {
        Some(GITHUB_MATRIX)
    } else if !job.checkout.is_empty() {
        Some("its checkout options differ from the planner's")
    } else {
        None
    })
}
