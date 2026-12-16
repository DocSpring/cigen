//! The setup config (`.circleci/config.yml`): parameters, orbs, commands and the setup workflow.
use crate::commands::build_commands_map;
use crate::context::{CircleciContext, JobVariant};
use crate::setup_job::build_setup_job;
use anyhow::Result;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

pub(crate) fn generate_setup_config(context: &CircleciContext) -> Result<Value> {
    let mut root = Mapping::new();
    root.insert(Value::String("version".into()), Value::String("2.1".into()));
    root.insert(Value::String("setup".into()), Value::Bool(true));

    let mut parameters = if let Some(Value::Mapping(params)) =
        context.raw_config.get(&Value::String("parameters".into()))
    {
        params.clone()
    } else {
        Mapping::new()
    };

    if !parameters.contains_key(&Value::String("skip_cache".into())) {
        let mut def = Mapping::new();
        def.insert(
            Value::String("type".into()),
            Value::String("boolean".into()),
        );
        def.insert(Value::String("default".into()), Value::Bool(false));
        def.insert(
            Value::String("description".into()),
            Value::String(
                "Run every job, even those that already passed with the same inputs".into(),
            ),
        );
        parameters.insert(Value::String("skip_cache".into()), Value::Mapping(def));
    }
    // `placements: { force_default }` (#863): every job in its default form.
    let force_default = &context.schema.placement_force_default;
    if !force_default.is_empty() && !parameters.contains_key(force_default.as_str()) {
        let mut def = Mapping::new();
        def.insert("type".into(), "boolean".into());
        def.insert("default".into(), Value::Bool(false));
        def.insert(
            "description".into(),
            "Run every job in its default form, whatever the placements command says".into(),
        );
        parameters.insert(force_default.as_str().into(), Value::Mapping(def));
    }
    root.insert(
        Value::String("parameters".into()),
        Value::Mapping(parameters),
    );

    let orbs = build_orbs_map();
    root.insert(Value::String("orbs".into()), Value::Mapping(orbs));

    let commands = build_commands_map(context)?;
    if !commands.is_empty() {
        root.insert(Value::String("commands".into()), Value::Mapping(commands));
    }

    let mut all_variants = Vec::new();
    let mut grouped_jobs: BTreeMap<String, Vec<&JobDefinition>> = BTreeMap::new();

    for job in &context.schema.jobs {
        let wf = if job.workflow.is_empty() {
            "ci"
        } else {
            &job.workflow
        };
        grouped_jobs.entry(wf.to_string()).or_default().push(job);
    }

    for wf_id in grouped_jobs.keys() {
        let variants = collect_job_variants_for_workflow(context, wf_id)?;
        all_variants.extend(variants);
    }

    let jobs = {
        let mut jobs_map = Mapping::new();
        jobs_map.insert(
            Value::String("setup".into()),
            build_setup_job(context, &all_variants)?,
        );
        jobs_map
    };
    root.insert(Value::String("jobs".into()), Value::Mapping(jobs));

    // Setup workflow
    let workflows = {
        let mut wf = Mapping::new();
        let mut setup_wf = Mapping::new();
        let mut entries = vec![Value::String("setup".into())];
        if crate::tag_pipelines::any(&context.triggers) {
            crate::tag_pipelines::add_filters(&mut entries);
        }
        setup_wf.insert(Value::String("jobs".into()), Value::Sequence(entries));
        wf.insert(Value::String("main".into()), Value::Mapping(setup_wf));
        wf
    };
    root.insert(Value::String("workflows".into()), Value::Mapping(workflows));

    Ok(Value::Mapping(root))
}

pub(crate) fn build_orbs_map() -> Mapping {
    let mut orbs = Mapping::new();
    orbs.insert(
        Value::String("continuation".into()),
        Value::String("circleci/continuation@2.0.2".into()),
    );
    orbs
}

pub(crate) fn collect_job_variants_for_workflow<'a>(
    context: &'a CircleciContext<'a>,
    workflow_id: &str,
) -> Result<Vec<JobVariant<'a>>> {
    let mut variants = Vec::new();
    for job in &context.schema.jobs {
        let job_workflow = if job.workflow.is_empty() {
            "ci"
        } else {
            &job.workflow
        };
        // A placed form (#863) stands in for its job only when the setup job picks it: it's a
        // job definition, never a workflow entry of its own.
        if job_workflow != workflow_id || !job.placement.is_empty() {
            continue;
        }

        variants.push(JobVariant {
            variant_name: job.id.clone(),
            job,
        });
    }
    Ok(variants)
}
