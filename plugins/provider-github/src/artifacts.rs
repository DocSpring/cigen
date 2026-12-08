//! Warnings for a job that downloads artifacts from a job that may upload nothing.
//!
//! A job with `skip: in_job` that finds its pass skips its steps, so it uploads no artifacts,
//! however the jobs that need it fare: `actions/download-artifact` in one of them then finds
//! nothing. Under `skip: planner` the planner runs every job a running planned job needs, so a
//! planned need never skips under it; but a job the planner leaves out (a GitHub matrix from an
//! expression, a Windows runner...) checks its own pass in the job, as under `skip: in_job`, and
//! so does each entry of a GitHub matrix it plans, when the plan runs it. Two more cases come from jobs whose `if` decides for themselves: a
//! `failure()` or bare `cancelled()` downloader stays out of the plan, so the plan may skip a
//! job it downloads from; and an `always()` or `!cancelled()` downloader the planner can't plan runs on every commit,
//! and so does every job it needs. cigen sees only `actions/download-artifact` steps; a download
//! in a script (`gh run download`) goes unseen.

use cigen::planning::condition::{configured_condition, decides_itself};
use cigen::planning::{SELF_DECIDED, downloads_artifacts, may_pass_on_nothing, unplanned_reason};
use cigen::plugin::protocol::{Diagnostic, JobDefinition, diagnostic};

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
            // A planned GitHub matrix still checks each entry's pass in the job.
            let planned_matrix = planned && cigen::planning::runs_github_matrix(need);
            if !need.skip_flow || (planned && !planned_matrix) {
                continue;
            }
            let (mut message, mut fix_hint) = if planned_matrix {
                (
                    format!(
                        "job `{}` downloads artifacts (`actions/download-artifact`), but `{}`, which it needs, runs GitHub's own matrix, and when the plan runs it each entry checks its own pass in the job and uploads nothing when it skips its steps; give `{}` a cigen `matrix:` instead, whose instances the planner plans as jobs of their own",
                        job.id, need.id, need.id
                    ),
                    "use a cigen `matrix:` for the job it downloads from".to_string(),
                )
            } else {
                (
                    format!(
                        "job `{}` downloads artifacts (`actions/download-artifact`), but `{}`, which it needs, checks its own pass in the job and uploads nothing when it skips its steps; let the planner plan `{}` (`skip: planner`, and see `cigen plan` for why it leaves a job out), so it runs `{}` whenever `{}` runs",
                        job.id, need.id, need.id, need.id, job.id
                    ),
                    "let the planner plan the job it downloads from".to_string(),
                )
            };
            // A download that may pass on nothing records only when the job it downloads from
            // ran its steps, which a job checking its own pass reads only of its direct needs.
            let direct = job
                .needs
                .iter()
                .any(|id| *id == need.id || *id == need.config_id);
            if may_pass_on_nothing(job) && !direct {
                message.push_str(&format!(
                    "; or name `{}` in `{}`'s own `needs`, or it never records its pass",
                    need.id, job.id
                ));
                fix_hint.push_str(", or name it in `needs`");
            }
            warnings.push(Diagnostic {
                level: diagnostic::Level::Warning as i32,
                code: CODE.to_string(),
                title: format!("`{}` may download nothing in workflow '{workflow}'", job.id),
                message,
                fix_hint,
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

pub(crate) use cigen::planning::producers::needs_of;
