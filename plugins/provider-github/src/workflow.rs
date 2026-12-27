//! Renders a cigen config as GitHub Actions workflow files, one per workflow.
use crate::context::Context as GenerationContext;
use crate::job::{build_jobs_mapping, install_job, local_clone, runner_speedups};
use crate::planner::{PLAN_JOB, declare_force_input, gate_job_name, plans_any};
use crate::yaml::make_diagnostic;
use anyhow::Context;
use cigen::plugin::protocol::*;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

pub(crate) fn build_workflow_fragments(
    schema: &CigenSchema,
    core_version: &str,
) -> (Vec<Fragment>, Vec<Diagnostic>) {
    let mut diagnostics = Vec::new();

    let context = match GenerationContext::from_schema(schema, core_version) {
        Ok(context) => context,
        Err(error) => return (vec![], vec![make_diagnostic("config", error)]),
    };
    let workflow_metadata = parse_workflow_metadata(schema, &mut diagnostics);
    let mut jobs_by_workflow: BTreeMap<String, Vec<JobDefinition>> = BTreeMap::new();
    for job in &schema.jobs {
        let workflow = if job.workflow.is_empty() {
            "ci"
        } else {
            &job.workflow
        };
        jobs_by_workflow
            .entry(workflow.to_string())
            .or_default()
            .push(job.clone());
    }

    let mut fragments = Vec::new();

    for jobs in jobs_by_workflow.values_mut() {
        jobs.sort_by(|a, b| a.id.cmp(&b.id));
    }
    // A workflow whose install job can't be found fails to render below, with that error.
    let planned_workflows = jobs_by_workflow
        .values()
        .filter(|jobs| install_job(jobs, &context).is_ok_and(|install| plans_any(jobs, install)))
        .count();

    for (workflow_name, jobs) in jobs_by_workflow {
        let metadata = workflow_metadata.get(&workflow_name);
        let gate = gate_job_name(&workflow_name, planned_workflows > 1);
        let install = install_job(&jobs, &context).ok().flatten();
        diagnostics.extend(crate::artifacts::warnings(&workflow_name, &jobs, install));
        if let Ok(Some(planning)) = crate::planner::Planning::new(&jobs, install, gate.clone()) {
            diagnostics.extend(planning.artifact_warnings(&workflow_name));
        }
        match render_workflow_file(&workflow_name, &jobs, metadata, &context, gate) {
            Ok(content) => {
                if let Ok(serde_yaml::Value::Mapping(file)) = serde_yaml::from_str(&content)
                    && let Some(serde_yaml::Value::Mapping(rendered)) = file.get("jobs")
                {
                    diagnostics.extend(runner_speedups::warnings(&workflow_name, &jobs, rendered));
                    diagnostics.extend(local_clone::warnings(&workflow_name, &jobs, rendered));
                }
                fragments.push(Fragment {
                    path: format!(".github/workflows/{workflow_name}.yml"),
                    content,
                    strategy: MergeStrategy::Replace as i32,
                    order: 0,
                    format: "yaml".to_string(),
                });
            }
            Err(error) => diagnostics.push(make_diagnostic(&workflow_name, error)),
        }
    }

    // The files jobs share, each only when a step names it, so a repository gets no file it
    // doesn't use.
    let candidates =
        crate::shared_files::candidates(&context, crate::step_scripts::files(schema.jobs.iter()));
    let texts: Vec<&str> = fragments
        .iter()
        .map(|fragment| fragment.content.as_str())
        .collect();
    let shared = crate::shared_files::files(&texts, &candidates);
    for (path, content) in shared {
        fragments.push(Fragment {
            path,
            content,
            strategy: MergeStrategy::Replace as i32,
            order: 0,
            format: "text".to_string(),
        });
    }

    (fragments, diagnostics)
}

pub(crate) fn parse_workflow_metadata(
    schema: &CigenSchema,
    diagnostics: &mut Vec<Diagnostic>,
) -> BTreeMap<String, Mapping> {
    let mut result = BTreeMap::new();
    for workflow in &schema.workflows {
        match serde_yaml::from_str::<Value>(&workflow.yaml) {
            Ok(Value::Mapping(mapping)) => {
                result.insert(workflow.id.clone(), mapping);
            }
            Ok(other) => diagnostics.push(make_diagnostic(
                &workflow.id,
                anyhow::anyhow!(
                    "Expected mapping for workflow metadata but found {:?}",
                    other
                ),
            )),
            Err(err) => diagnostics.push(make_diagnostic(
                &workflow.id,
                anyhow::anyhow!("Failed to parse workflow metadata: {err}"),
            )),
        }
    }
    result
}

pub(crate) fn render_workflow_file(
    workflow_name: &str,
    jobs: &[JobDefinition],
    metadata: Option<&Mapping>,
    context: &GenerationContext,
    gate: String,
) -> anyhow::Result<String> {
    let mut workflow_map = metadata.cloned().unwrap_or_else(Mapping::new);
    // The top-level `github:` block applies to every workflow; a workflow's own keys win.
    for (key, value) in &context.workflow_defaults {
        if !workflow_map.contains_key(key) {
            workflow_map.insert(key.clone(), value.clone());
        }
    }
    let jobs_key = Value::String("jobs".into());
    workflow_map.remove(&jobs_key);

    let name_key = Value::String("name".into());
    if !workflow_map.contains_key(&name_key) {
        workflow_map.insert(
            name_key.clone(),
            Value::String(workflow_name.to_uppercase()),
        );
    }

    let on_key = Value::String("on".into());
    if !workflow_map.contains_key(&on_key) {
        workflow_map.insert(on_key.clone(), default_on_value(&context.default_branch));
    }

    let mut context = context.clone();
    context.workflow_working_directory = crate::working_directory::sets_default(&workflow_map);
    context.merge_queue = crate::planner::triggers_merge_group(workflow_map.get(&on_key));
    context.workflow_permissions = workflow_map.get("permissions").cloned();
    context.workflow_env_text = ["env", "defaults"]
        .iter()
        .filter_map(|key| workflow_map.get(*key))
        .map(|value| serde_yaml::to_string(value).unwrap_or_default())
        .collect();
    let mut jobs_mapping = build_jobs_mapping(jobs, &context, gate)?;
    crate::job_ids::check(workflow_name, &jobs_mapping)?;
    // Each hash step gets the login expressions its job's images are pulled with (#956).
    crate::logins::pass(&mut jobs_mapping);
    if jobs_mapping.contains_key(PLAN_JOB)
        && let Some(on) = workflow_map.get_mut(&on_key)
    {
        declare_force_input(on);
    }
    // The speedups script, once for every job whose first step runs it (`runner_speedups:`).
    let speedups = jobs_mapping.values().any(|job| {
        job.get("steps")
            .and_then(Value::as_sequence)
            .is_some_and(|steps| runner_speedups::runs_script(steps))
    });
    if speedups {
        let env = workflow_map
            .entry(Value::String("env".into()))
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        if let Value::Mapping(env) = env {
            env.insert(
                Value::String(runner_speedups::VARIABLE.into()),
                Value::String(runner_speedups::SCRIPT.into()),
            );
        }
    }
    // The local clone's scripts, once for every job that runs them (`local_clone:`).
    let local_clones = jobs_mapping.values().any(|job| {
        job.get("steps")
            .and_then(Value::as_sequence)
            .is_some_and(|steps| local_clone::runs_scripts(steps))
    });
    if local_clones {
        let env = workflow_map
            .entry(Value::String("env".into()))
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        if let Value::Mapping(env) = env {
            env.insert(
                Value::String(local_clone::PREPARE_VARIABLE.into()),
                Value::String(local_clone::PREPARE.into()),
            );
            env.insert(
                Value::String(local_clone::VERIFY_VARIABLE.into()),
                Value::String(local_clone::VERIFY.into()),
            );
        }
    }
    workflow_map.insert(Value::String("jobs".into()), Value::Mapping(jobs_mapping));

    // The core puts cigen's header in front (`cigen::generated::stamp`).
    let rendered = serde_yaml::to_string(&workflow_map)
        .with_context(|| format!("Failed to serialize workflow {workflow_name}"))?;
    Ok(crate::pin_comments::annotate(&rendered))
}

pub(crate) fn default_on_value(default_branch: &str) -> Value {
    let mut push_mapping = Mapping::new();
    push_mapping.insert(
        Value::String("branches".into()),
        Value::Sequence(vec![Value::String(default_branch.into())]),
    );

    let mut on_mapping = Mapping::new();
    // A merge queue waits for the required checks of its merge group, and they report only if
    // the workflow runs on `merge_group`. Without a queue the event never fires.
    on_mapping.insert(
        Value::String("merge_group".into()),
        Value::Mapping(Mapping::new()),
    );
    on_mapping.insert(
        Value::String("pull_request".into()),
        Value::Mapping(Mapping::new()),
    );
    on_mapping.insert(Value::String("push".into()), Value::Mapping(push_mapping));
    Value::Mapping(on_mapping)
}
