//! The setup config (`.circleci/config.yml`): parameters, orbs, commands and the setup workflow.
use crate::commands::build_commands_map;
use crate::context::{CircleciContext, JobVariant};
use crate::setup_job::build_setup_job;
use anyhow::Result;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// Declares cigen's own pipeline parameters among the config's: `skip_cache`, and the placements'
/// `force_default` parameter. The setup config, the continued config and the continuation all
/// read the config's `parameters:`, so a job in the continued config reads them the usual way
/// (`<< pipeline.parameters.skip_cache >>`), and CircleCI carries a pipeline's values into it
/// (#879). A project parameter of the same name is refused.
pub(crate) fn add_setup_parameters(raw_config: &mut Value, force_default: &str) -> Result<()> {
    let mut own = vec![(
        "skip_cache",
        "Run every job, even those that already passed with the same inputs",
        "cigen declares it: a pipeline started with it set runs every job".to_string(),
    )];
    if !force_default.is_empty() {
        own.push((
            force_default,
            "Run every job in its default form, whatever the placements command says",
            format!("`placements: {{ force_default: {force_default} }}` declares it"),
        ));
    }
    let Value::Mapping(root) = raw_config else {
        anyhow::bail!("the CircleCI config isn't a mapping");
    };
    let parameters = root
        .entry("parameters".into())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    let Value::Mapping(parameters) = parameters else {
        anyhow::bail!("the CircleCI `parameters:` isn't a mapping");
    };
    for (name, description, why) in own {
        if parameters.contains_key(name) {
            anyhow::bail!(
                "`circleci: {{ parameters: {{ {name} }} }}` declares the pipeline parameter `{name}`, and {why}: rename yours"
            );
        }
        let mut definition = Mapping::new();
        definition.insert("type".into(), "boolean".into());
        definition.insert("default".into(), Value::Bool(false));
        definition.insert("description".into(), description.into());
        parameters.insert(name.into(), Value::Mapping(definition));
    }
    Ok(())
}

pub(crate) fn generate_setup_config(context: &CircleciContext) -> Result<Value> {
    let mut root = Mapping::new();
    root.insert(Value::String("version".into()), Value::String("2.1".into()));
    root.insert(Value::String("setup".into()), Value::Bool(true));

    // The project's, with cigen's own (`add_setup_parameters`)
    let parameters = if let Some(Value::Mapping(params)) =
        context.raw_config.get(&Value::String("parameters".into()))
    {
        params.clone()
    } else {
        Mapping::new()
    };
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

    let all_variants = all_job_variants(context)?;

    let jobs = {
        let mut jobs_map = Mapping::new();
        jobs_map.insert(
            Value::String("setup".into()),
            build_setup_job(context, &all_variants)?,
        );
        jobs_map
    };
    root.insert(Value::String("jobs".into()), Value::Mapping(jobs));

    // The setup workflow, named `setup` so that it never reads as one of the project's own
    // workflows (#1115).
    let workflows = {
        let mut wf = Mapping::new();
        let mut setup_wf = Mapping::new();
        let mut entries = vec![Value::String("setup".into())];
        if crate::tag_pipelines::any(&context.triggers) {
            crate::tag_pipelines::add_filters(&mut entries);
        }
        setup_wf.insert(Value::String("jobs".into()), Value::Sequence(entries));
        wf.insert(Value::String("setup".into()), Value::Mapping(setup_wf));
        wf
    };
    root.insert(Value::String("workflows".into()), Value::Mapping(workflows));

    Ok(Value::Mapping(root))
}

/// Every job's variants, workflow by workflow: what the setup job plans.
pub(crate) fn all_job_variants<'a>(
    context: &'a CircleciContext<'a>,
) -> Result<Vec<JobVariant<'a>>> {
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
        all_variants.extend(collect_job_variants_for_workflow(context, wf_id)?);
    }
    Ok(all_variants)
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
