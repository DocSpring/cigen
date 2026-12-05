//! Which jobs of a GitHub workflow the planner (`skip: planner`) plans, and why it leaves out
//! the others. The GitHub provider generates the planner from this, and `cigen plan` run
//! locally reads the same answer, so the two never disagree.

pub mod condition;
mod install;
pub mod local;
mod os;

pub use install::{cigen_from, install_job, runner_platforms};
pub use os::WINDOWS_REASON;

use crate::plugin::protocol::JobDefinition;
use anyhow::Result;

/// Job `id`'s pass key, `cigen/<scheme>/<generation>/<job>/<hash>`, where the planner looks
/// its pass up and records it. The hash covers the job's runner, so the key needs no OS part.
pub fn pass_key(id: &str, hash: &str) -> String {
    format!("cigen/1/0/{id}/{hash}")
}

/// The reason given for a job that runs GitHub's own matrix (`strategy`).
pub const GITHUB_MATRIX: &str = "it runs GitHub's own matrix, so each entry checks its own pass";

/// The reason given for a job that calls a reusable workflow (`github: { uses }`).
pub const REUSABLE_CALLER: &str =
    "it calls a reusable workflow, whose own jobs check nothing cigen hashes";

/// The reason given for a job whose own `if` calls `failure()`, `always()` or `cancelled()`.
pub const SELF_DECIDED: &str =
    "its `if` calls `failure()`, `always()` or `cancelled()`, so it decides itself when it runs";

/// Why the planner leaves a job out, or `None` if it plans it.
pub fn unplanned_reason(
    job: &JobDefinition,
    install_job: Option<&str>,
) -> Result<Option<&'static str>> {
    let own = condition::configured_condition(job)?;
    Ok(if install_job == Some(job.id.as_str()) {
        Some("it builds the cigen the planner runs")
    } else if job.extra.contains_key("uses") {
        Some(REUSABLE_CALLER)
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
    } else if let Some(reason) = os::os_reason(job) {
        Some(reason)
    } else if !job.checkout.is_empty() {
        Some("its checkout options differ from the planner's")
    } else {
        None
    })
}
