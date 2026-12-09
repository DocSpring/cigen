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

/// Each later step a vouched step makes always run, in job order: it runs after the vouched
/// step, which may have written project files cigen didn't see. `generate` names them.
pub fn later(config: &CigenConfig) -> Vec<String> {
    let mut out = Vec::new();
    for job_id in config.jobs.keys() {
        for entry in super::vouched_steps(config, job_id).unwrap_or_default() {
            for step in &entry.later {
                out.push(format!("in job `{job_id}`, {}", after(step, &entry.step)));
            }
        }
    }
    out
}

/// Why `step` is refused after the vouched step `vouched`.
pub fn after(step: &str, vouched: &str) -> String {
    if step.ends_with(AT_END) {
        return format!(
            "step {step}, runs after vouched step {vouched}, which may have replaced programs it runs: it \
             can't move and a vouch can't go on it, so rewrite the vouched step so cigen reads all of it, and \
             drop the vouch"
        );
    }
    if unvouchable(step) {
        return format!(
            "step {step} runs after vouched step {vouched}, {UNVOUCHABLE}: move it before the vouched step"
        );
    }
    format!(
        "step {step} runs after vouched step {vouched}, which may have written project files: vouch it too, \
         or move it before"
    )
}

/// Why a `uses:` or `- modules:` step after an unread vouched step makes the job run.
const UNVOUCHABLE: &str =
    "which may have replaced programs it runs (a vouch can't go on a `uses:` or `- modules:` step)";

/// How a step a module adds at the end of the job is labelled in `later`.
const AT_END: &str = ", which a module adds at the end of the job";

/// The label of `name`, a step a module adds at the end of the job, in `later`.
pub(crate) fn at_end(name: &str) -> String {
    format!("`{name}`{AT_END}")
}

/// Whether the later step labelled `step` is a `uses:` or `- modules:` step, which can't hold a
/// vouch (`steps::unvouchable`).
fn unvouchable(step: &str) -> bool {
    step.starts_with("`uses: ") || step.starts_with("`- modules:") || step.ends_with(AT_END)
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
    if !entry.later.is_empty() {
        let steps: Vec<&str> = entry.later.iter().map(String::as_str).collect();
        parts.push(format!(
            "a vouch covers its own step, not what it leaves behind, so the job always runs for the later \
             steps {} until each is vouched too or moved before it{}",
            steps.join(", "),
            match (
                steps.iter().any(|step| step.ends_with(AT_END)),
                steps.iter().any(|step| unvouchable(step)),
            ) {
                (true, _) => {
                    " (a step a module adds at the end of the job can't move: rewrite the vouched step so cigen \
                     reads all of it; a `uses:` or `- modules:` step can only move)"
                }
                (false, true) => " (a `uses:` or `- modules:` step can only move)",
                (false, false) => "",
            }
        ));
    }
    if parts.is_empty() {
        parts.push("cigen reads all of it, so the vouch overrides nothing: remove it".to_string());
    }
    format!("{head}: {}", parts.join(". "))
}
