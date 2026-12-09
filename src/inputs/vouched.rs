//! `validate`'s warning for each step a job vouches for (`vouch:`, #431): the reason, and the
//! refusals the vouch turned into notes, so a vouch is never silent.

use super::steps::Vouched;
use crate::schema::CigenConfig;

/// The warnings' code, stable for `--format json`.
pub const CODE: &str = "vouched_step";

/// One warning per step each job vouches for, in job order. A job whose steps can't be read
/// from the config is left to the errors and warnings that say so.
pub fn warnings(config: &CigenConfig) -> Vec<String> {
    let mut out = Vec::new();
    for job_id in config.jobs.keys() {
        for entry in super::vouched_steps(config, job_id).unwrap_or_default() {
            out.push(message(job_id, &entry));
        }
    }
    out
}

/// The jobs that may skip only because a vouch turned a refusal into a note, in job order:
/// `generate` names them, so a vouch is never silent there either.
pub fn skipping(config: &CigenConfig) -> Vec<String> {
    (config.jobs.keys())
        .filter(|job_id| {
            let entries = super::vouched_steps(config, job_id).unwrap_or_default();
            !entries.is_empty()
                && entries.iter().all(|entry| entry.kept.is_empty())
                && entries.iter().any(|entry| !entry.refused.is_empty())
        })
        .cloned()
        .collect()
}

/// What the vouch for `entry` in `job_id` did.
pub fn message(job_id: &str, entry: &Vouched) -> String {
    let head = format!(
        "job `{job_id}` vouches for step {} ({:?})",
        entry.step, entry.reason
    );
    let refused: Vec<&str> = entry.refused.iter().map(String::as_str).collect();
    let kept: Vec<&str> = entry.kept.iter().map(String::as_str).collect();
    let mut parts = Vec::new();
    if !refused.is_empty() {
        parts.push(format!(
            "cigen can't read all of it and lets the job skip anyway, its files and the reason hashed; \
             the vouch overrides: {}",
            refused.join("; ")
        ));
    }
    if !kept.is_empty() {
        parts.push(format!(
            "the vouch can't cover {}, so the job still always runs: use `working-directory:` instead of \
             a `cd`, write settings in a step of their own that cigen reads, or move the commands into a \
             script file the step names",
            kept.join("; ")
        ));
    }
    if parts.is_empty() {
        parts.push("cigen reads all of it, so the vouch overrides nothing: remove it".to_string());
    }
    format!("{head}: {}", parts.join(". "))
}
