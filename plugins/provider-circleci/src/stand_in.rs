//! A job's stand-in on CircleCI (`when_skipped:`, #573): steps that run in the job's place when
//! the setup job skips it on its pass, for an outside service that expects one report from the
//! job on every pipeline.
//!
//! The stand-in, `cigen_skipped_<job>`, is a definition in the continued config with no workflow
//! entry, so CircleCI never runs it from the config as written: a pipeline whose plan failed or
//! was turned off (`skip_cache`, `force_default`, no token) runs the job and never its stand-in.
//! `cigen plan --circleci-continue` adds its entry in the job's place when the job skips on its
//! pass, and not when the job is left out for another reason (`plan_circleci::stand_ins`).
//!
//! It takes the job's executor (its image, without services), environment, resource class and
//! the rest of its `circleci:` block, and the plan gives its entry the job's `context`, so it has
//! the job's secrets. Not `parallelism`: one container reports. It has no hash step and records
//! no pass. Its gate marker counts as the job's report, so a stand-in that fails fails the gate.
//! A checkout comes first only with `checkout: true`.

use crate::context::CircleciContext;
use crate::gate::marker_steps_named;
use crate::job::{build_checkout_invocation, job_checkout, job_settings};
use crate::steps::convert_steps_list;
use anyhow::Result;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::Value;

/// The stand-in of the job defined as `definition` (its key under `jobs:`).
pub(crate) fn name(definition: &str) -> String {
    format!("{}{definition}", cigen::planning::STAND_IN_PREFIX)
}

/// The stand-in's definition.
pub(crate) fn stand_in_job(
    job: &JobDefinition,
    definition: &str,
    context: &CircleciContext,
) -> Result<Value> {
    let mut map = job_settings(job, context)?;
    // The job's own image only: its services start for its tests, not for a report.
    match crate::job_keys::docker_image(job) {
        Some(_) => {
            if let Some(Value::Sequence(entries)) = map.get_mut("docker") {
                entries.truncate(1);
            }
        }
        None => {
            map.remove("docker");
        }
    }
    map.remove("parallelism");
    let mut steps = Vec::new();
    if job.when_skipped_checkout {
        steps.push(build_checkout_invocation(&job_checkout(
            job,
            &context.checkout,
        )?));
    }
    steps.extend(convert_steps_list(&job.when_skipped_steps)?);
    steps.extend(marker_steps_named(&name(definition)));
    map.insert("steps".into(), Value::Sequence(steps));
    Ok(Value::Mapping(map))
}

/// The error for a job with `when_skipped:` that the setup job never skips.
pub(crate) fn never_skips(job: &JobDefinition) -> anyhow::Error {
    anyhow::anyhow!(
        "job '{}' has `when_skipped:`, but the setup job never skips it, so its stand-in would never run: `cigen explain {}` says why; fix that, or remove `when_skipped:`",
        job.id,
        if job.config_id.is_empty() {
            &job.id
        } else {
            &job.config_id
        }
    )
}
