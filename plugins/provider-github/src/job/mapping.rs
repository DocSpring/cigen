//! The workflow's `jobs:` mapping: each rendered job, with the planner and gate jobs around them.
use super::{cigen_from, install_job, render_job};
use crate::context::Context;
use crate::planner::{PLAN_JOB, Planning};
use crate::runs_on::RunsOn;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// The workflow's jobs, with the planner and gate jobs when the planner plans any (the gate
/// named `gate`).
pub(crate) fn build_jobs_mapping(
    jobs: &[JobDefinition],
    context: &Context,
    gate: String,
) -> anyhow::Result<Mapping> {
    if let Some(error) = crate::runs_on::environment_error(jobs) {
        anyhow::bail!(error);
    }
    jobs.iter()
        .try_for_each(crate::steps::check_job_condition)?;
    let install_job = install_job(jobs, context)?;
    // `artifacts:` hands outputs on through the Actions cache, which a pass store replaces: the
    // config refuses the two together, and no job may save its outputs where no plan looks.
    if context.pass_store.is_some()
        && let Some(job) = jobs.iter().find(|job| !job.artifacts.is_empty())
    {
        anyhow::bail!(
            "job '{}' lists `artifacts:` in a config with a `pass_store`, which hands no outputs on yet: drop one of them",
            job.id
        );
    }
    let planning = Planning::new(jobs, install_job, gate)?;
    let runs_on = RunsOn::of(jobs);
    let mut mapping = Mapping::new();
    if let Some(planning) = &planning {
        let mut plan = planning.plan_job(context)?;
        pin_steps(&mut plan, context);
        mapping.insert(PLAN_JOB.into(), Value::Mapping(plan));
    }
    for job in jobs {
        let rendered = render_job(
            job,
            context,
            jobs,
            cigen_from(job, jobs, install_job),
            planning.as_ref(),
            &runs_on,
        )?;
        // A planned job's stand-in runs in its place when the plan skips it (`stand_in.rs`).
        let stand_in = match &planning {
            Some(planning) if job.when_skipped && planning.is_planned(&job.id) => Some(
                crate::stand_in::planned_job(job, &rendered, context, planning)?,
            ),
            _ => None,
        };
        mapping.insert(Value::String(job.id.clone()), Value::Mapping(rendered));
        if let Some(stand_in) = stand_in {
            mapping.insert(
                Value::String(crate::stand_in::name(&job.id)),
                Value::Mapping(stand_in),
            );
        }
    }
    if let Some(planning) = &planning {
        for (name, mut job) in planning.behind_jobs(context)? {
            pin_steps(&mut job, context);
            mapping.insert(name.into(), Value::Mapping(job));
        }
        let mut gate = planning.gate_job(context)?;
        pin_steps(&mut gate, context);
        mapping.insert(planning.gate_name().into(), Value::Mapping(gate));
    }
    Ok(mapping)
}

/// Starts every `run:` step of the planner, a job behind a deciding need or the gate (all of
/// them cigen's) in the workspace root, when the workflow sets a default working directory.
fn pin_steps(job: &mut Mapping, context: &Context) {
    if !context.workflow_working_directory {
        return;
    }
    if let Some(Value::Sequence(steps)) = job.get_mut("steps") {
        for step in steps.iter_mut().filter_map(Value::as_mapping_mut) {
            crate::working_directory::pin_to_workspace(step);
        }
    }
}
