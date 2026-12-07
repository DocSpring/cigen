//! Jobs a downloader waits for that may upload nothing: they check their own pass in the job
//! (`skip: in_job`, or a job the planner leaves out) and skip their steps when they find it.
//! When one of the downloader's downloads can pass on nothing (`continue-on-error`...), each
//! such job says whether it ran its steps (`cigen_ran`), and the downloader records its pass
//! only when every one did (#273, #279, #280). A download that fails when its artifact is
//! missing needs none of this: the downloader passing proves the artifact was there.

use crate::planner::Planning;
use crate::skip::SkipFlow;
use anyhow::{Result, bail};
use cigen::planning::condition::{configured_condition, runs_only_on_failure_or_cancel};
use cigen::planning::may_pass_on_nothing;
use cigen::plugin::protocol::{JobDefinition, step::StepType};
use serde_yaml::{Mapping, Value};

/// The output that says whether a job with a skip flow in the job ran its steps: `true`, or
/// `false` when it found its pass and skipped them.
pub(crate) const RAN_OUTPUT: &str = "cigen_ran";

/// Actions that never upload an artifact; any other action may (a composite or third-party
/// action can call `actions/upload-artifact` itself).
const NEVER_UPLOAD: [&str; 4] = [
    "actions/checkout@",
    "actions/download-artifact@",
    "actions/cache",
    "actions/setup-",
];

/// Whether `job` may upload artifacts: an action other than those that never do (among them
/// `actions/upload-artifact`), or a step cigen expands (a command, a step group) that may hold
/// one. An upload in a script goes unseen.
pub(crate) fn may_upload(job: &JobDefinition) -> bool {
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

/// Whether a job with a skip flow in the job says whether it ran (`RAN_OUTPUT`): one that may
/// upload, and isn't a GitHub matrix, whose instances share one set of outputs.
pub(crate) fn reports_ran(job: &JobDefinition) -> bool {
    may_upload(job) && !job.extra.contains_key("strategy")
}

/// Adds `RAN_OUTPUT` to a job with skip flow `flow`, when a job in `jobs` reads it.
pub(crate) fn add_ran_output(
    job: &JobDefinition,
    flow: &SkipFlow,
    job_map: &mut Mapping,
    jobs: &[JobDefinition],
    planning: Option<&Planning>,
) -> Result<()> {
    let read = jobs.iter().any(|other| {
        producers(other, jobs, planning).is_some_and(|ids| ids.contains(&job.id.as_str()))
    });
    if !read {
        return Ok(());
    }
    let outputs = job_map
        .entry("outputs".into())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    let Value::Mapping(outputs) = outputs else {
        bail!("job '{}': `outputs` must be a mapping", job.id);
    };
    if outputs.contains_key(RAN_OUTPUT) {
        bail!(
            "job '{}' has an output named `{RAN_OUTPUT}`, which cigen sets on a job that checks its own pass: rename it",
            job.id
        );
    }
    outputs.insert(
        RAN_OUTPUT.into(),
        Value::String(format!("${{{{ {} }}}}", flow.condition)),
    );
    Ok(())
}

/// The jobs whose `RAN_OUTPUT` must be `true` before `job` records its pass: each job it waits
/// for, directly or not, that may upload, checks its own pass in the job (a skip flow, and not
/// planned), and doesn't run only on `failure()` or `cancelled()` (it skips on every green run,
/// the only kind that records). Empty when none of `job`'s downloads can pass on nothing (or it
/// downloads nothing). `None` when one of them can't say (a GitHub matrix), so `job` never
/// records.
pub(crate) fn producers<'a>(
    job: &JobDefinition,
    jobs: &'a [JobDefinition],
    planning: Option<&Planning>,
) -> Option<Vec<&'a str>> {
    if !may_pass_on_nothing(job) {
        return Some(Vec::new());
    }
    let mut found = Vec::new();
    for need in crate::artifacts::needs_of(job, jobs) {
        let in_job =
            need.skip_flow && !planning.is_some_and(|planning| planning.is_planned(&need.id));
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

/// Lets `job`'s own skip flow record only when every producer it waits for ran its steps. It
/// reads only the jobs it needs directly (GitHub's `needs` context), so behind one it waits for
/// through another job, it never records.
pub(crate) fn guard_record(
    flow: &mut SkipFlow,
    job: &JobDefinition,
    jobs: &[JobDefinition],
    planning: Option<&Planning>,
) {
    match producers(job, jobs, planning) {
        Some(ids) if ids.iter().all(|id| job.needs.iter().any(|need| need == id)) => {
            let clauses: Vec<String> = ids
                .iter()
                .map(|id| format!("needs.{id}.outputs.{RAN_OUTPUT} == 'true'"))
                .collect();
            if !clauses.is_empty() {
                flow.record_only_when(&clauses.join(" && "));
            }
        }
        _ => flow.never_record(),
    }
}
