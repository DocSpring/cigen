//! Renders one job: its runner, `needs`, environment and steps, wrapped in the skip flow when
//! the job declares inputs.
use crate::context::Context;
use crate::runner::{determine_runner, job_needs_node_runtime};
use crate::services::add_services;
use crate::setup::{
    build_checkout_step, build_package_cache_steps, download_cigen_step, install_node_runtime_step,
    make_cigen_executable_step,
};
use crate::skip::build_skip_flow;
use crate::steps::apply_condition;
use crate::user_steps::render_steps;
use crate::yaml::{map_from_string_map, parse_yaml_value};
use anyhow::Context as _;
use cigen::plugin::protocol::*;
use serde_yaml::{Mapping, Value};

pub(crate) fn build_jobs_mapping(
    jobs: &[JobDefinition],
    context: &Context,
) -> anyhow::Result<Mapping> {
    let mut mapping = Mapping::new();
    let has_builder = jobs.iter().any(|job| job.id == "build_cigen");
    for job in jobs {
        let rendered = render_job(job, context, has_builder)?;
        mapping.insert(Value::String(job.id.clone()), Value::Mapping(rendered));
    }
    Ok(mapping)
}

pub(crate) fn render_job(
    job: &JobDefinition,
    context: &Context,
    has_builder: bool,
) -> anyhow::Result<Mapping> {
    let mut job_map = Mapping::new();

    for (key, value_yaml) in &job.extra {
        job_map.insert(Value::String(key.clone()), parse_yaml_value(value_yaml));
    }

    let runs_on_key = Value::String("runs-on".into());
    if !job_map.contains_key(&runs_on_key) {
        let (runs_on, container) = determine_runner(&job.image);
        if let Some(runs_on_value) = runs_on {
            job_map.insert(runs_on_key.clone(), runs_on_value);
        }
        if let Some(container_value) = container {
            job_map.insert(Value::String("container".into()), container_value);
        }
    }

    if !job.needs.is_empty() {
        job_map.insert(
            Value::String("needs".into()),
            Value::Sequence(job.needs.iter().cloned().map(Value::String).collect()),
        );
    }

    // Auto-add dependency on builder job if one exists
    if has_builder && job.id != "build_cigen" {
        let needs_key = Value::String("needs".into());
        match job_map.get_mut(&needs_key) {
            Some(Value::Sequence(seq)) => {
                if !seq
                    .iter()
                    .any(|value| matches!(value, Value::String(s) if s == "build_cigen"))
                {
                    seq.push(Value::String("build_cigen".into()));
                }
            }
            _ => {
                job_map.insert(
                    needs_key,
                    Value::Sequence(vec![Value::String("build_cigen".into())]),
                );
            }
        }
    }

    if !job.env.is_empty() {
        let env_key = Value::String("env".into());
        if !job_map.contains_key(&env_key) {
            job_map.insert(env_key, map_from_string_map(&job.env));
        }
    }

    add_services(job, context, &mut job_map)?;

    // Determine if this job uses skip flow (has source_files and is not the builder)
    tracing::debug!("Job {} source_files: {:?}", job.id, job.source_files);
    let has_source_files = !job.source_files.is_empty();
    let is_builder_job = job.id == "build_cigen";
    let skip_flow = if is_builder_job || !has_source_files {
        None
    } else {
        Some(build_skip_flow(&job.id, &context.config_flag))
    };

    // Check what dependencies are actually needed
    let package_cache_steps = build_package_cache_steps(job);
    let has_download_step = has_builder && !is_builder_job;
    let user_steps = render_steps(&job.steps, context, &mut Vec::new())
        .with_context(|| format!("job '{}'", job.id))?;
    let needs_node_runtime = job_needs_node_runtime(
        &user_steps,
        skip_flow.is_some(),
        has_download_step,
        &package_cache_steps,
    );

    let skip_condition = skip_flow.as_ref().map(|flow| flow.condition.as_str());

    let mut steps: Vec<Value> = Vec::new();

    // PHASE 1: Minimal setup for skip check (checkout + cigen binary)
    let checkout_step = build_checkout_step(job);
    steps.push(Value::Mapping(checkout_step));

    // Download cigen binary if there's a builder job and this isn't it
    // The binary is needed for skip flow hash computation and may be used by job steps
    if has_builder && !is_builder_job {
        steps.push(Value::Mapping(download_cigen_step()));
        steps.push(Value::Mapping(make_cigen_executable_step()));
    }

    // PHASE 2: Skip check (before installing any heavy dependencies)
    if let Some(flow) = &skip_flow {
        steps.push(Value::Mapping(flow.compute_step.clone()));
        steps.push(Value::Mapping(flow.restore_step.clone()));
        steps.push(Value::Mapping(flow.skip_step.clone()));
    }

    // PHASE 3: Dependencies (only if not skipped)
    // Node runtime for actions (only when needed and not skipped)
    if needs_node_runtime {
        let mut node_step = install_node_runtime_step();
        if let Some(condition) = skip_condition {
            apply_condition(&mut node_step, condition);
        }
        steps.push(Value::Mapping(node_step));
    }

    // Package cache steps (only if not skipped)
    for mut cache_step in package_cache_steps.into_iter() {
        if let Some(condition) = skip_condition {
            apply_condition(&mut cache_step, condition);
        }
        steps.push(Value::Mapping(cache_step));
    }

    // PHASE 4: User-defined steps (only if not skipped)
    for mut rendered in user_steps {
        if let Some(condition) = skip_condition {
            apply_condition(&mut rendered, condition);
        }
        steps.push(Value::Mapping(rendered));
    }

    // PHASE 5: Record completion (only if not skipped)
    if let Some(flow) = skip_flow {
        steps.push(Value::Mapping(flow.record_step));
    }

    job_map.insert(Value::String("steps".into()), Value::Sequence(steps));

    Ok(job_map)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job_with_sources(id: &str, sources: &[&str]) -> JobDefinition {
        JobDefinition {
            id: id.to_string(),
            image: "rust:latest".to_string(),
            source_files: sources.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn builder_job_does_not_receive_download_step() {
        let job = job_with_sources("build_cigen", &[]);
        let commands = Default::default();
        let context = Context {
            commands: &commands,
            services: Mapping::new(),
            workflow_defaults: Mapping::new(),
            config_file: "cigen.yml".into(),
            config_flag: String::new(),
        };
        let rendered = render_job(&job, &context, true).unwrap();

        let steps_key = Value::String("steps".into());
        let step_values: Vec<Value> = rendered
            .get(&steps_key)
            .and_then(Value::as_sequence)
            .cloned()
            .unwrap_or_default();

        let name_key = Value::String("name".into());
        let names: Vec<String> = step_values
            .iter()
            .filter_map(Value::as_mapping)
            .filter_map(|mapping| mapping.get(&name_key))
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();

        assert!(names.contains(&"Checkout repository".to_string()));
        assert!(
            !names
                .iter()
                .any(|name| name == "Download cigen binary" || name == "Prepare cigen binary")
        );
    }
}
