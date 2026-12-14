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
use crate::planner::{PLAN_JOB, Planning};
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
    planning: &Planning,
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
    let skipped = format!(
        "needs.{PLAN_JOB}.outputs.{} == 'skip'",
        planning.output("plan", &job.id)
    );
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
    let plan = format!("needs.{PLAN_JOB}.outputs");
    let hash = format!("{plan}.{}", planning.output("hash", &job.id));
    let passed_sha = format!("{plan}.{}", planning.output("passed_sha", &job.id));
    let mut steps = steps(job, context, true)?;
    // A job `env:` that is one expression can't take them: each step gets them instead.
    if !add_env(&mut stand_in, &hash, &passed_sha) {
        for step in &mut steps {
            if !add_env(step, &hash, &passed_sha) {
                return Err(env_expression(job));
            }
        }
    }
    stand_in.insert(
        "steps".into(),
        Value::Sequence(steps.into_iter().map(Value::Mapping).collect()),
    );
    Ok(stand_in)
}

/// The variable that holds the skipped job's hash, for its stand-in (#642).
pub(crate) const HASH_VAR: &str = "CIGEN_SKIPPED_HASH";

/// The variable that holds the commit whose run passed at that hash, which the skip reuses, or
/// nothing when that isn't known (#642).
pub(crate) const PASSED_SHA_VAR: &str = "CIGEN_SKIPPED_PASSED_SHA";

/// Sets [`HASH_VAR`] and [`PASSED_SHA_VAR`] in `target`'s `env` (a job's or a step's) from the
/// GitHub expressions `hash` and `passed_sha`, beside any `env` it has. An `env` that is one
/// expression (`${{ fromJSON(...) }}`) can't take more: then it returns false and adds nothing.
pub(crate) fn add_env(target: &mut Mapping, hash: &str, passed_sha: &str) -> bool {
    if !target.contains_key("env") {
        target.insert("env".into(), Value::Mapping(Mapping::new()));
    }
    let Some(Value::Mapping(env)) = target.get_mut("env") else {
        return false;
    };
    env.insert(HASH_VAR.into(), Value::String(format!("${{{{ {hash} }}}}")));
    env.insert(
        PASSED_SHA_VAR.into(),
        Value::String(format!("${{{{ {passed_sha} }}}}")),
    );
    true
}

/// The error for a `when_skipped` step of `job` whose `env:` is one expression, which can't take
/// the variables.
pub(crate) fn env_expression(job: &JobDefinition) -> anyhow::Error {
    anyhow::anyhow!(
        "job '{}' has a `when_skipped:` step whose `env:` is one expression, so cigen can't give it {HASH_VAR} and {PASSED_SHA_VAR}: write that step's `env:` as a mapping of names to values",
        job.id
    )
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
