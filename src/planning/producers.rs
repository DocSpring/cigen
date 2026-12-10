//! When a downloader may record its pass on GitHub. A job it waits for that checks its own pass
//! in the job (`skip: in_job`, or a job the planner leaves out) skips its steps when it finds
//! that pass, and uploads nothing. When one of the downloader's downloads can pass on nothing
//! ([`may_pass_on_nothing`]), each such job says whether it ran its steps (the GitHub provider's
//! `cigen_ran` output), and the downloader records only when every one did (#273, #279, #280).
//! The GitHub provider generates this rule and `cigen replay` models it (#285), both from here.

use super::condition::{configured_condition, runs_only_on_failure_or_cancel};
use super::may_pass_on_nothing;
use crate::plugin::protocol::JobDefinition;
use crate::plugin::protocol::step::StepType;
use std::collections::BTreeSet;

/// Actions that never upload an artifact; any other action may (a composite or third-party
/// action can call `actions/upload-artifact` itself).
const NEVER_UPLOAD: [&str; 4] = [
    "actions/checkout@",
    "actions/download-artifact@",
    "actions/cache",
    "actions/setup-",
];

/// Every job `job` needs, directly or through other jobs, in the order first found. A need names
/// a job's id, or the config id its matrix instances share.
pub fn needs_of<'a>(job: &JobDefinition, jobs: &'a [JobDefinition]) -> Vec<&'a JobDefinition> {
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

/// Whether `job` may upload artifacts: an action other than those that never do (among them
/// `actions/upload-artifact`), or a step cigen expands (a command, a step group) that may hold
/// one. An upload in a script goes unseen.
pub fn may_upload(job: &JobDefinition) -> bool {
    job.steps.iter().any(|step| match &step.step_type {
        // GitHub reads an action's owner and name in any case.
        Some(StepType::Uses(uses)) => {
            let module = uses.module.trim().to_ascii_lowercase();
            !NEVER_UPLOAD.iter().any(|prefix| module.starts_with(prefix))
        }
        Some(StepType::Custom(_)) => true,
        _ => false,
    })
}

/// Whether a job with a skip flow in the job can say whether it ran: one that may upload, and
/// isn't a GitHub matrix, whose instances share one set of outputs.
pub fn reports_ran(job: &JobDefinition) -> bool {
    may_upload(job) && !job.extra.contains_key("strategy")
}

/// The jobs that must have run their steps before `job` records its pass: each job it waits
/// for, directly or not, that may upload, checks its own pass in the job (a skip flow, and not
/// `is_planned`: a planned GitHub matrix's entries run their steps whenever a downloader runs),
/// and doesn't run only on `failure()` or `cancelled()` (it skips on every green
/// run, the only kind that records). Empty when none of `job`'s downloads can pass on nothing
/// (or it downloads nothing). `None` when one of them can't say (a GitHub matrix), so `job`
/// never records.
pub fn producers<'a>(
    job: &JobDefinition,
    jobs: &'a [JobDefinition],
    is_planned: &dyn Fn(&str) -> bool,
) -> Option<Vec<&'a str>> {
    if !may_pass_on_nothing(job) {
        return Some(Vec::new());
    }
    let mut found = Vec::new();
    for need in needs_of(job, jobs) {
        // A planned GitHub matrix's entries check their own pass only when no downloader of
        // theirs runs (#608), so for this one they run their steps.
        let in_job = need.skip_flow && !is_planned(&need.id);
        let failure_only = configured_condition(need)
            .ok()
            .flatten()
            .is_some_and(|own| runs_only_on_failure_or_cancel(&own));
        if !in_job || failure_only || !may_upload(need) {
            continue;
        }
        if !reports_ran(need) {
            return None;
        }
        found.push(need.id.as_str());
    }
    Some(found)
}

/// The producers ([`producers`]) that must have run their steps before `job` records its pass,
/// or `None` when it never records. The planner's gate reads every job a planned `job` waits
/// for; a job that checks its own pass in the job reads only those it needs directly (GitHub's
/// `needs` context), so behind a producer it reaches through another job, it never records.
pub fn records_when<'a>(
    job: &JobDefinition,
    jobs: &'a [JobDefinition],
    is_planned: &dyn Fn(&str) -> bool,
) -> Option<Vec<&'a str>> {
    let ids = producers(job, jobs, is_planned)?;
    let reads = |id: &&str| job.needs.iter().any(|need| need == id);
    (is_planned(&job.id) || ids.iter().all(reads)).then_some(ids)
}
