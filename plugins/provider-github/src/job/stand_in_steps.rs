//! A stand-in's steps (`when_skipped:`, #545) in a job that checks its own pass.

use crate::skip::SkipFlow;
use crate::steps::apply_step_condition;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::Value;

/// Adds `job`'s stand-in steps to `steps`, under its skip step's condition, when the job checks
/// its own pass: they run when the skip step did. Under the planner a planned job's stand-in is
/// a job of its own (`mapping.rs`), so nothing is added; a job with neither never skips, an
/// error.
pub(super) fn in_job_stand_in(
    job: &JobDefinition,
    context: &crate::context::Context,
    skip_flow: Option<&SkipFlow>,
    planned: bool,
    steps: &mut Vec<Value>,
) -> anyhow::Result<()> {
    if !job.when_skipped || planned {
        return Ok(());
    }
    let Some(flow) = skip_flow else {
        return Err(crate::stand_in::never_skips(job));
    };
    let skipped = flow
        .skip_step
        .get("if")
        .and_then(Value::as_str)
        .expect("the skip step has a condition")
        .to_string();
    for mut step in crate::stand_in::steps(job, context, false)? {
        apply_step_condition(&mut step, &skipped);
        steps.push(Value::Mapping(step));
    }
    Ok(())
}
