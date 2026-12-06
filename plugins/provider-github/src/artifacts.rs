//! Warnings for a job that downloads artifacts from a job that may upload nothing.
//!
//! A job with `skip: in_job` that finds its pass skips its steps, so it uploads no artifacts,
//! however the jobs that need it fare: `actions/download-artifact` in one of them then finds
//! nothing. Under `skip: planner` the planner runs every job a running planned job needs, so a
//! planned need never skips under it; but a job the planner leaves out (a GitHub
//! `strategy.matrix`, a Windows runner...) checks its own pass in the job, as under
//! `skip: in_job`. Two more cases come from jobs whose `if` decides for themselves: a
//! `failure()` or bare `cancelled()` downloader stays out of the plan, so the plan may skip a
//! job it downloads from; and an `always()` or `!cancelled()` downloader the planner can't plan runs on every commit,
//! and so does every job it needs. cigen sees only `actions/download-artifact` steps; a download
//! in a script (`gh run download`) goes unseen.

use cigen::planning::condition::{
    configured_condition, decides_itself, runs_only_on_failure_or_cancel,
};
use cigen::planning::{SELF_DECIDED, downloads_artifacts, unplanned_reason};
use cigen::plugin::protocol::{Diagnostic, JobDefinition, diagnostic};
use std::collections::BTreeSet;

pub(crate) const CODE: &str = "GITHUB_ARTIFACT_FROM_SKIPPING_JOB";

/// One warning per job with an `actions/download-artifact` step and per job it needs, directly
/// or through other jobs, that skips its steps in the job: one with a skip flow that the
/// planner doesn't plan (`skip: in_job` among them). `install_job` is the workflow's
/// `cigen_install` job, if it has one.
pub(crate) fn warnings(
    workflow: &str,
    jobs: &[JobDefinition],
    install_job: Option<&str>,
) -> Vec<Diagnostic> {
    let mut warnings = Vec::new();
    for job in jobs.iter().filter(|job| downloads_artifacts(job)) {
        if let Some(warning) = self_decided_warning(workflow, job, jobs, install_job) {
            warnings.push(warning);
        }
        for need in needs_of(job, jobs) {
            let planned = matches!(unplanned_reason(need, install_job), Ok(None));
            if !need.skip_flow || planned {
                continue;
            }
            warnings.push(Diagnostic {
                level: diagnostic::Level::Warning as i32,
                code: CODE.to_string(),
                title: format!("`{}` may download nothing in workflow '{workflow}'", job.id),
                message: format!(
                    "job `{}` downloads artifacts (`actions/download-artifact`), but `{}`, which it needs, checks its own pass in the job and uploads nothing when it skips its steps; let the planner plan `{}` (`skip: planner`, and see `cigen plan` for why it leaves a job out), so it runs `{}` whenever `{}` runs",
                    job.id, need.id, need.id, need.id, job.id
                ),
                fix_hint: "let the planner plan the job it downloads from".to_string(),
                loc: None,
            });
        }
    }
    warnings
}

/// A warning for a downloader whose own `if` decides for itself, under `skip: planner`: one the
/// planner leaves out for it (`failure()`, a bare `cancelled()`) while the plan may skip a job it downloads from, or
/// one the planner would plan but can't (no `inputs`, a GitHub matrix...), so that it and every
/// job it needs run on every commit.
fn self_decided_warning(
    workflow: &str,
    job: &JobDefinition,
    jobs: &[JobDefinition],
    install_job: Option<&str>,
) -> Option<Diagnostic> {
    if job.skip_mode != "planner" {
        return None;
    }
    let own = configured_condition(job).ok().flatten()?;
    if !decides_itself(&own) {
        return None;
    }
    let reason = unplanned_reason(job, install_job).ok().flatten()?;
    let (message, fix_hint) = if reason == SELF_DECIDED {
        let planned: Vec<String> = needs_of(job, jobs)
            .into_iter()
            .filter(|need| matches!(unplanned_reason(need, install_job), Ok(None)))
            .map(|need| format!("`{}`", need.id))
            .collect();
        if planned.is_empty() {
            return None;
        }
        let message = format!(
            "job `{}` downloads artifacts (`actions/download-artifact`) and its `if` (`{own}`) runs it only when something failed or was cancelled, so the planner leaves it out, but it needs {}, which the plan may skip, and a skipped job uploads nothing: let its downloads tolerate a missing artifact (`continue-on-error: true`), or download only from jobs the planner leaves out",
            job.id,
            planned.join(", ")
        );
        (message, "let the downloads tolerate a missing artifact")
    } else {
        let message = format!(
            "job `{}` downloads artifacts and its `if` runs it whatever its needs did, so the planner would plan it and the jobs it downloads from together, but it can't ({reason}): it runs on every commit, and so does every job it needs. Give it `inputs` (and no GitHub matrix or other reason `cigen plan` gives) so they can skip",
            job.id
        );
        (message, "give the downloading job `inputs`")
    };
    Some(Diagnostic {
        level: diagnostic::Level::Warning as i32,
        code: CODE.to_string(),
        title: format!("`{}` may download nothing in workflow '{workflow}'", job.id),
        message,
        fix_hint: fix_hint.to_string(),
        loc: None,
    })
}

/// Whether `job` downloads artifacts and waits, directly or not, for a job the plan doesn't run
/// that skips its own steps in the job when it finds its pass (`skip: in_job`, or one the planner
/// leaves out): that job then uploads nothing, and a `continue-on-error` download lets `job` pass
/// on nothing, so it must not record (#279). A need that runs only when something failed or was
/// cancelled doesn't count: it skips on every green run, the only kind that records.
pub(crate) fn may_download_nothing(
    job: &JobDefinition,
    jobs: &[JobDefinition],
    planning: Option<&crate::planner::Planning>,
) -> bool {
    downloads_artifacts(job)
        && needs_of(job, jobs).into_iter().any(|need| {
            need.skip_flow
                && !planning.is_some_and(|planning| planning.is_planned(&need.id))
                && !configured_condition(need)
                    .ok()
                    .flatten()
                    .is_some_and(|own| runs_only_on_failure_or_cancel(&own))
        })
}

/// Every job `job` needs, directly or through other jobs, in the order first found. A need names
/// a job's id, or the config id its matrix instances share.
pub(crate) fn needs_of<'a>(
    job: &JobDefinition,
    jobs: &'a [JobDefinition],
) -> Vec<&'a JobDefinition> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut found = Vec::new();
    let mut queue: Vec<&str> = job.needs.iter().map(String::as_str).collect();
    while let Some(need) = queue.pop() {
        let matches = jobs
            .iter()
            .filter(|candidate| candidate.id == need || candidate.config_id == need);
        for candidate in matches {
            if seen.insert(candidate.id.as_str()) {
                found.push(candidate);
                queue.extend(candidate.needs.iter().map(String::as_str));
            }
        }
    }
    found
}
