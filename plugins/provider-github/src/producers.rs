//! Jobs a downloader waits for that may upload nothing: they check their own pass in the job
//! (`skip: in_job`, or a job the planner leaves out) and skip their steps when they find it.
//! When one of the downloader's downloads can pass on nothing (`continue-on-error`...), each
//! such job says whether it ran its steps (`cigen_ran`), and the downloader records its pass
//! only when every one did (#273, #279, #280). A download that fails when its artifact is
//! missing needs none of this: the downloader passing proves the artifact was there.

use crate::planner::Planning;
use crate::skip::SkipFlow;
use anyhow::{Result, bail};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// The output that says whether a job with a skip flow in the job ran its steps: `true`, or
/// `false` when it found its pass and skipped them.
pub(crate) const RAN_OUTPUT: &str = "cigen_ran";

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

/// The jobs whose `RAN_OUTPUT` must be `true` before `job` records its pass
/// ([`cigen::planning::producers::producers`]), with `planning`'s planned jobs.
pub(crate) fn producers<'a>(
    job: &JobDefinition,
    jobs: &'a [JobDefinition],
    planning: Option<&Planning>,
) -> Option<Vec<&'a str>> {
    let is_planned = |id: &str| planning.is_some_and(|planning| planning.is_planned(id));
    cigen::planning::producers::producers(job, jobs, &is_planned)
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
    let is_planned = |id: &str| planning.is_some_and(|planning| planning.is_planned(id));
    match cigen::planning::producers::records_when(job, jobs, &is_planned) {
        Some(ids) => {
            let clauses: Vec<String> = ids
                .iter()
                .map(|id| format!("needs.{id}.outputs.{RAN_OUTPUT} == 'true'"))
                .collect();
            if !clauses.is_empty() {
                flow.record_only_when(&clauses.join(" && "));
            }
        }
        None => flow.never_record(),
    }
}
