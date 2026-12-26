//! The continued main config (`.circleci/main.yml`) and its workflows.
use crate::commands::build_commands_map;
use crate::conditions::build_circleci_when;
use crate::context::{CircleciContext, JobVariant};
use crate::gate::{gate_entry, gate_job, gate_name};
use crate::job::convert_job;
use crate::recorder;
use crate::setup_config::{build_orbs_map, collect_job_variants_for_workflow};
use crate::yaml::parse_yaml_value;
use anyhow::{Result, bail};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

pub(crate) fn generate_main_config(context: &CircleciContext) -> Result<Value> {
    let mut root = Mapping::new();
    root.insert(Value::String("version".into()), Value::String("2.1".into()));

    if let Some(params) = context.raw_config.get(&Value::String("parameters".into())) {
        root.insert(Value::String("parameters".into()), params.clone());
    }

    let mut orbs = build_orbs_map();
    if let Some(Value::Mapping(user_orbs)) = context.raw_config.get(&Value::String("orbs".into())) {
        for (k, v) in user_orbs {
            orbs.insert(k.clone(), v.clone());
        }
    }
    root.insert(Value::String("orbs".into()), Value::Mapping(orbs));

    let commands = build_commands_map(context)?;
    if !commands.is_empty() {
        root.insert(Value::String("commands".into()), Value::Mapping(commands));
    }

    let mut grouped_jobs: BTreeMap<String, Vec<&JobDefinition>> = BTreeMap::new();
    for job in &context.schema.jobs {
        let wf = if job.workflow.is_empty() {
            "ci"
        } else {
            &job.workflow
        };
        grouped_jobs.entry(wf.to_string()).or_default().push(job);
    }

    let mut all_variants = Vec::new();
    let mut workflow_variants_map: BTreeMap<String, Vec<JobVariant>> = BTreeMap::new();

    for wf_id in grouped_jobs.keys() {
        let variants = collect_job_variants_for_workflow(context, wf_id)?;
        workflow_variants_map.insert(wf_id.clone(), variants.clone());
        all_variants.extend(variants);
    }

    for variant in &all_variants {
        if variant.variant_name.starts_with("cigen_gate") {
            bail!(
                "Job `{}`: names starting with `cigen_gate` are reserved for the job cigen adds to check that every job passed. Rename the job.",
                variant.variant_name
            );
        }
        if variant
            .variant_name
            .starts_with(cigen::planning::STAND_IN_PREFIX)
        {
            bail!(
                "Job `{}`: names starting with `{}` are reserved for the jobs cigen adds to report in a skipped job's place. Rename the job.",
                variant.variant_name,
                cigen::planning::STAND_IN_PREFIX
            );
        }
        if variant.variant_name.starts_with(recorder::PREFIX) {
            bail!(
                "Job `{}`: names starting with `{}` are reserved for the jobs cigen adds to record a parallel job's pass. Rename the job.",
                variant.variant_name,
                recorder::PREFIX
            );
        }
    }

    let mut jobs_map = Mapping::new();
    for variant in &all_variants {
        if let Some(job_def) = convert_job(variant, context)? {
            jobs_map.insert(Value::String(variant.variant_name.clone()), job_def);
        }
    }
    // Each stand-in's definition (#573), for the setup job to put in its job's place when the
    // job skips on its pass. It has no workflow entry, so no other path runs it.
    for variant in &all_variants {
        let job = variant.job;
        if !job.when_skipped {
            continue;
        }
        if !crate::passes::is_planned(job, context) {
            return Err(crate::stand_in::never_skips(job));
        }
        jobs_map.insert(
            Value::String(crate::stand_in::name(&variant.variant_name)),
            crate::stand_in::stand_in_job(job, &variant.variant_name, context)?,
        );
    }
    // Each placed form's definition (#863), for the setup job to put in its job's place.
    for job in crate::placements::forms(context) {
        let variant = JobVariant {
            variant_name: job.id.clone(),
            job,
        };
        if let Some(job_def) = convert_job(&variant, context)? {
            jobs_map.insert(
                Value::String(crate::placements::definition_name(job)),
                job_def,
            );
        }
    }

    let workflow_count = workflow_variants_map.len();
    let mut workflows_map = Mapping::new();
    for (wf_id, variants) in workflow_variants_map {
        let mut wf_def = build_workflow_def(context, &wf_id, &variants)?;
        let checked: Vec<&JobDefinition> = variants
            .iter()
            .map(|variant| variant.job)
            // A job that waits whatever the result reports on the run: the gate never waits
            // for it (#846).
            .filter(|job| !is_approval(job) && !job.after_finished)
            .collect();
        let gate = gate_name(&wf_id, workflow_count);
        jobs_map.insert(Value::String(gate.clone()), gate_job(&checked, context)?);
        if let Some(Value::Sequence(entries)) = wf_def.get_mut("jobs") {
            for variant in &variants {
                if !recorder::has_recorder(variant.job, context)? {
                    continue;
                }
                jobs_map.insert(
                    Value::String(recorder::recorder_name(variant.job)),
                    recorder::recorder_job(variant.job, context),
                );
                entries.push(recorder::recorder_entry(variant));
            }
            entries.push(gate_entry(&gate, &checked));
            if context
                .triggers
                .get(&wf_id)
                .is_some_and(|triggers| triggers.tags.is_some())
            {
                crate::tag_pipelines::add_filters(entries);
            }
        }
        workflows_map.insert(Value::String(wf_id), wf_def);
    }
    root.insert(Value::String("jobs".into()), Value::Mapping(jobs_map));
    root.insert(
        Value::String("workflows".into()),
        Value::Mapping(workflows_map),
    );

    Ok(Value::Mapping(root))
}

pub(crate) fn build_workflow_def(
    context: &CircleciContext,
    workflow_id: &str,
    variants: &[JobVariant],
) -> Result<Value> {
    let mut workflow_map = Mapping::new();

    let run_when = match context.workflow_conditions.get(workflow_id) {
        Some(conditions) => build_circleci_when(conditions)?,
        None => None,
    };
    let triggers = context
        .triggers
        .get(workflow_id)
        .map(|triggers| crate::triggers::when(workflow_id, triggers, context.scheduled_signal))
        .transpose()?;
    let when = match (triggers, run_when) {
        (Some(triggers), Some(run_when)) => {
            let mut and = Mapping::new();
            and.insert("and".into(), Value::Sequence(vec![triggers, run_when]));
            Some(Value::Mapping(and))
        }
        (triggers, run_when) => triggers.or(run_when),
    };
    if let Some(when) = when {
        workflow_map.insert(Value::String("when".into()), when);
    }

    workflow_map.insert(
        Value::String("jobs".into()),
        Value::Sequence(build_workflow_jobs_sequence(variants)?),
    );

    Ok(Value::Mapping(workflow_map))
}

/// A `requires` item: the job's name, or `name: terminal` for an `after` job of a job that
/// waits whatever the result (`after_all: finished`, #846), so it runs once that job finished,
/// failed or not.
fn requires_item(job: &JobDefinition, need: &str) -> Value {
    if job.after_finished && job.after.iter().any(|after| after == need) {
        let mut item = Mapping::new();
        item.insert(Value::String(need.into()), Value::String("terminal".into()));
        Value::Mapping(item)
    } else {
        Value::String(need.into())
    }
}

pub(crate) fn build_workflow_jobs_sequence(variants: &[JobVariant]) -> Result<Vec<Value>> {
    let mut entries = Vec::new();
    for variant in variants {
        let job = variant.job;

        if is_approval(job) {
            let mut job_config = Mapping::new();
            job_config.insert(
                Value::String("type".into()),
                Value::String("approval".into()),
            );

            if !job.needs.is_empty() {
                let mut requires = Vec::new();
                for need in &job.needs {
                    requires.push(Value::String(need.clone()));
                }
                job_config.insert(Value::String("requires".into()), Value::Sequence(requires));
            }

            let mut wrapper = Mapping::new();
            wrapper.insert(
                Value::String(variant.variant_name.clone()),
                Value::Mapping(job_config),
            );
            entries.push(Value::Mapping(wrapper));
            continue;
        }

        let mut job_config = Mapping::new();
        if !job.needs.is_empty() {
            let requires = job
                .needs
                .iter()
                .map(|need| requires_item(job, need))
                .collect();
            job_config.insert(Value::String("requires".into()), Value::Sequence(requires));
        }
        job_config.extend(crate::job_keys::workflow_entry_keys(job)?);
        if job_config.is_empty() {
            entries.push(Value::String(variant.variant_name.clone()));
        } else {
            let mut wrapper = Mapping::new();
            wrapper.insert(
                Value::String(variant.variant_name.clone()),
                Value::Mapping(job_config),
            );
            entries.push(Value::Mapping(wrapper));
        }
    }
    Ok(entries)
}

/// Whether the job is a CircleCI approval job (`type: approval`), which has no steps.
pub(crate) fn is_approval(job: &JobDefinition) -> bool {
    job.extra
        .get("type")
        .and_then(|raw| parse_yaml_value(raw).ok())
        .is_some_and(|value| value.as_str() == Some("approval"))
}
