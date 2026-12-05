//! A warning for a job that downloads artifacts from a job that can skip its own steps.
//!
//! A job with `skip: in_job` that finds its pass skips its steps, so it uploads no artifacts,
//! however the jobs that need it fare: `actions/download-artifact` in one of them then finds
//! nothing. Under `skip: planner` the planner runs every job a running job needs, so a planned
//! need never skips under a job that runs. cigen sees only `actions/download-artifact` steps; a
//! download in a script (`gh run download`) goes unseen.

use cigen::plugin::protocol::{Diagnostic, JobDefinition, diagnostic, step};
use std::collections::BTreeSet;

pub(crate) const CODE: &str = "GITHUB_ARTIFACT_FROM_SKIPPING_JOB";

/// One warning per job with an `actions/download-artifact` step and per job it needs, directly
/// or through other jobs, that skips its steps in the job.
pub(crate) fn warnings(workflow: &str, jobs: &[JobDefinition]) -> Vec<Diagnostic> {
    let mut warnings = Vec::new();
    for job in jobs.iter().filter(|job| downloads_artifacts(job)) {
        for need in needs_of(job, jobs) {
            if !(need.skip_flow && need.skip_mode == "in_job") {
                continue;
            }
            warnings.push(Diagnostic {
                level: diagnostic::Level::Warning as i32,
                code: CODE.to_string(),
                title: format!("`{}` may download nothing in workflow '{workflow}'", job.id),
                message: format!(
                    "job `{}` downloads artifacts (`actions/download-artifact`), but `{}`, which it needs, checks its own pass in the job and uploads nothing when it skips its steps; give the workflow `skip: planner` (and `{}` no `skip: in_job`), so the planner runs `{}` whenever `{}` runs",
                    job.id, need.id, need.id, need.id, job.id
                ),
                fix_hint: "use `skip: planner`".to_string(),
                loc: None,
            });
        }
    }
    warnings
}

fn downloads_artifacts(job: &JobDefinition) -> bool {
    job.steps.iter().any(|step| match &step.step_type {
        Some(step::StepType::Uses(uses)) => {
            uses.module.trim().starts_with("actions/download-artifact@")
        }
        _ => false,
    })
}

/// Every job `job` needs, directly or through other jobs, in the order first found. A need names
/// a job's id, or the config id its matrix instances share.
fn needs_of<'a>(job: &JobDefinition, jobs: &'a [JobDefinition]) -> Vec<&'a JobDefinition> {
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
