//! A job's stand-in (`when_skipped:`, #545): steps that run in the job's place when it skips, for
//! a job that reports to an outside service that expects one report per commit.
//!
//! - **Under the planner** the stand-in is a job of its own, `cigen_skipped_<job>`, which needs
//!   only `cigen_plan` and runs when, and only when, the plan is `skip`. It takes the job's
//!   runner, container, `env`, `environment`, `permissions`, `defaults` and timeout, so it has the
//!   job's secrets, but not its services, outputs, matrix or concurrency group. The gate needs it
//!   and fails when it fails, or when it skipped though the plan skipped the job (`cigen::gate`,
//!   `stand_in`). It never records a pass and saves nothing: it has no hash.
//! - **When the job checks its own pass** (`skip: in_job`), the steps run after the job's own,
//!   only when its skip step ran, after the job's checkout.
//!
//! A checkout comes first only with `checkout: true`: most stand-ins only post a status.
use crate::context::Context;
use crate::planner::PLAN_JOB;
use crate::setup::build_checkout_step;
use crate::user_steps::render_steps;
use anyhow::{Context as _, Result};
use cigen::planning::condition::configured_condition;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

pub(crate) fn name(job_id: &str) -> String {
    format!("{}{job_id}", cigen::planning::STAND_IN_PREFIX)
}

/// The stand-in's steps, rendered: a checkout first when it asks for one and runs in a job of its
/// own (`own_job`); in the job itself, the job's checkout has run.
pub(crate) fn steps(job: &JobDefinition, context: &Context, own_job: bool) -> Result<Vec<Mapping>> {
    let mut steps = Vec::new();
    if own_job && job.when_skipped_checkout {
        steps.push(build_checkout_step(job));
    }
    steps.extend(
        render_steps(&job.when_skipped_steps, context, &mut Vec::new())
            .with_context(|| format!("job '{}', `when_skipped`", job.id))?,
    );
    Ok(steps)
}

/// The stand-in job for planned `job`, from the job as rendered.
pub(crate) fn planned_job(
    job: &JobDefinition,
    rendered: &Mapping,
    context: &Context,
) -> Result<Mapping> {
    let mut stand_in = Mapping::new();
    if let Some(Value::String(own)) = rendered.get("name") {
        stand_in.insert("name".into(), Value::String(format!("{own} (skipped)")));
    }
    stand_in.insert(
        "needs".into(),
        Value::Sequence(vec![Value::String(PLAN_JOB.into())]),
    );
    // The job's own `if` holds for its stand-in too: a deploy that runs only on a push has a
    // stand-in that runs only on a push, never on a pull request with the job's secrets.
    let skipped = format!("needs.{PLAN_JOB}.outputs.plan_{} == 'skip'", job.id);
    let condition = match configured_condition(job)? {
        Some(own) => format!("{skipped} && ({own})"),
        None => skipped,
    };
    stand_in.insert(
        "if".into(),
        Value::String(format!("${{{{ {condition} }}}}")),
    );
    for key in cigen::planning::STAND_IN_JOB_KEYS {
        if let Some(value) = rendered.get(*key) {
            stand_in.insert((*key).into(), value.clone());
        }
    }
    let steps = steps(job, context, true)?;
    stand_in.insert(
        "steps".into(),
        Value::Sequence(steps.into_iter().map(Value::Mapping).collect()),
    );
    Ok(stand_in)
}

/// The error for a job with `when_skipped:` that this workflow never skips.
pub(crate) fn never_skips(job: &JobDefinition) -> anyhow::Error {
    anyhow::anyhow!(
        "job '{}' has `when_skipped:`, but it never skips here, so its stand-in would never run: `cigen explain {}` says why; fix that, or remove `when_skipped:`",
        job.id,
        if job.config_id.is_empty() {
            &job.id
        } else {
            &job.config_id
        }
    )
}
