//! The continued main config (`.circleci/main.yml`) and its workflows.
use crate::commands::build_commands_map;
use crate::conditions::build_circleci_when;
use crate::context::{CircleciContext, JobVariant};
use crate::job::convert_job;
use crate::setup_config::{build_orbs_map, collect_job_variants_for_workflow};
use crate::yaml::parse_yaml_value;
use anyhow::Result;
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

    let mut jobs_map = Mapping::new();
    for variant in &all_variants {
        if let Some(job_def) = convert_job(variant, context)? {
            jobs_map.insert(Value::String(variant.variant_name.clone()), job_def);
        }
    }
    root.insert(Value::String("jobs".into()), Value::Mapping(jobs_map));

    let mut workflows_map = Mapping::new();
    for (wf_id, variants) in workflow_variants_map {
        let wf_def = build_workflow_def(context, &wf_id, &variants)?;
        workflows_map.insert(Value::String(wf_id), wf_def);
    }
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

    if let Some(conditions) = context.workflow_conditions.get(workflow_id)
        && let Some(when_value) = build_circleci_when(conditions)?
    {
        workflow_map.insert(Value::String("when".into()), when_value);
    }

    workflow_map.insert(
        Value::String("jobs".into()),
        Value::Sequence(build_workflow_jobs_sequence(variants)),
    );

    Ok(Value::Mapping(workflow_map))
}

pub(crate) fn build_workflow_jobs_sequence(variants: &[JobVariant]) -> Vec<Value> {
    let mut entries = Vec::new();
    for variant in variants {
        let job = variant.job;

        // Check if job type is approval
        let is_approval = if let Some(extra_type) = job.extra.get("type") {
            if let Ok(val) = parse_yaml_value(extra_type) {
                val.as_str() == Some("approval")
            } else {
                false
            }
        } else {
            false
        };

        if is_approval {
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

        if job.needs.is_empty() {
            entries.push(Value::String(variant.variant_name.clone()));
        } else {
            let mut requires = Vec::new();
            for need in &job.needs {
                requires.push(Value::String(need.clone()));
            }
            let mut job_config = Mapping::new();
            job_config.insert(Value::String("requires".into()), Value::Sequence(requires));
            let mut wrapper = Mapping::new();
            wrapper.insert(
                Value::String(variant.variant_name.clone()),
                Value::Mapping(job_config),
            );
            entries.push(Value::Mapping(wrapper));
        }
    }
    entries
}
