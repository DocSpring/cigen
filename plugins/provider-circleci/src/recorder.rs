//! Recorder jobs: how a job with `parallelism` records its pass. Each container saving its own
//! would record a pass when one container passed and another failed, so the job records nothing
//! itself. Its recorder, `cigen_record_<job>`, requires it, so CircleCI runs the recorder only
//! when every container succeeded. The recorder checks out, installs cigen, hashes the job from
//! the checkout as the setup job does (in the setup job's image), and saves the pass under the
//! usual key (`passes.rs`), fork builds excepted.
//!
//! The gate doesn't check recorders: a recorder that fails leaves no pass, so the job runs next
//! time, which is safe. `cigen plan` leaves a recorder out with its job, finding it by
//! `CIGEN_RECORDS` in its environment.
use crate::context::{CircleciContext, JobVariant};
use crate::install::install_step;
use crate::job::build_checkout_invocation;
use crate::passes::{ToolchainCheck, hash_step, is_planned, parallelism, record_steps};
use crate::setup_job::setup_executor;
use crate::yaml::single;
use anyhow::Result;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// Names starting with this are reserved for recorders.
pub(crate) use cigen::skip_flow::CIRCLECI_RECORDER_PREFIX as PREFIX;
use cigen::skip_flow::CIRCLECI_RECORDS_VAR;

/// Whether `job` gets a recorder: it's planned and runs in several containers, and there's no
/// pass store (with one, the gate records it: `store.rs`).
pub(crate) fn has_recorder(job: &JobDefinition, context: &CircleciContext) -> Result<bool> {
    Ok(context.store.is_none() && is_planned(job, context) && parallelism(job)? > 1)
}

pub(crate) fn recorder_name(job: &JobDefinition) -> String {
    format!("{PREFIX}{}", job.id)
}

/// The recorder's definition.
pub(crate) fn recorder_job(job: &JobDefinition, context: &CircleciContext) -> Value {
    let mut map = setup_executor(context);
    let mut env = Mapping::new();
    env.insert(CIRCLECI_RECORDS_VAR.into(), job.id.clone().into());
    map.insert("environment".into(), Value::Mapping(env));
    let mut steps = vec![
        build_checkout_invocation(&context.checkout),
        install_step(&context.version),
        hash_step(job, context),
    ];
    // It doesn't install the job's toolchains: it checks the ones each container left in the
    // workspace (`toolchains.rs`).
    let check = if job.modules_digest.is_empty() {
        ToolchainCheck::None
    } else {
        steps.push(crate::toolchains::attach_step());
        ToolchainCheck::Containers(parallelism(job).unwrap_or(1))
    };
    steps.extend(record_steps(
        job,
        check,
        None,
        crate::tag_pipelines::any(&context.triggers),
    ));
    map.insert("steps".into(), Value::Sequence(steps));
    Value::Mapping(map)
}

/// The recorder's workflow entry: it requires the job, with the default status (success).
pub(crate) fn recorder_entry(variant: &JobVariant) -> Value {
    let mut settings = Mapping::new();
    settings.insert(
        "requires".into(),
        Value::Sequence(vec![variant.variant_name.clone().into()]),
    );
    single(&recorder_name(variant.job), Value::Mapping(settings))
}
