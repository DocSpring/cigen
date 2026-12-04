//! Renders one job: its runner, `needs`, environment and steps, wrapped in the skip flow when
//! the job declares inputs.
use crate::setup::{
    build_checkout_step, build_package_cache_steps, download_cigen_step, install_node_runtime_step,
    make_cigen_executable_step,
};
use crate::skip::build_skip_flow;
use crate::steps::{apply_condition, convert_run_step, convert_uses_step, step_requires_node};
use crate::yaml::{map_from_string_map, parse_yaml_value};
use anyhow::Context;
use cigen::plugin::protocol::*;
use serde_yaml::{Mapping, Value};

pub(crate) fn build_jobs_mapping(
    workflow_name: &str,
    jobs: &[JobDefinition],
) -> anyhow::Result<Mapping> {
    let mut mapping = Mapping::new();
    let has_builder = jobs.iter().any(|job| job.id == "build_cigen");
    for job in jobs {
        let rendered = render_job(job, workflow_name, has_builder)?;
        mapping.insert(Value::String(job.id.clone()), Value::Mapping(rendered));
    }
    Ok(mapping)
}

pub(crate) fn render_job(
    job: &JobDefinition,
    _workflow_name: &str,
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

    // Determine if this job uses skip flow (has source_files and is not the builder)
    tracing::debug!("Job {} source_files: {:?}", job.id, job.source_files);
    let has_source_files = !job.source_files.is_empty();
    let is_builder_job = job.id == "build_cigen";
    let skip_flow = if is_builder_job || !has_source_files {
        None
    } else {
        Some(build_skip_flow(&job.id))
    };

    // Check what dependencies are actually needed
    let package_cache_steps = build_package_cache_steps(job);
    let has_download_step = has_builder && !is_builder_job;
    let needs_node_runtime = job_needs_node_runtime(
        job,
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
    for (index, step) in job.steps.iter().enumerate() {
        if let Some(step_type) = &step.step_type {
            let context = || format!("job '{}', step {}", job.id, index + 1);
            let mut rendered = match step_type {
                step::StepType::Run(run) => convert_run_step(run).with_context(context)?,
                step::StepType::Uses(uses) => convert_uses_step(uses).with_context(context)?,
                step::StepType::RestoreCache(_) | step::StepType::SaveCache(_) => {
                    continue;
                }
                step::StepType::Custom(_) => continue,
            };
            if let Some(condition) = skip_condition {
                apply_condition(&mut rendered, condition);
            }
            steps.push(Value::Mapping(rendered));
        }
    }

    // PHASE 5: Record completion (only if not skipped)
    if let Some(flow) = skip_flow {
        steps.push(Value::Mapping(flow.record_step));
    }

    job_map.insert(Value::String("steps".into()), Value::Sequence(steps));

    Ok(job_map)
}

/// Check if job needs Node runtime (for GitHub Actions that require it)
pub(crate) fn job_needs_node_runtime(
    job: &JobDefinition,
    has_skip_flow: bool,
    has_download_step: bool,
    package_cache_steps: &[Mapping],
) -> bool {
    // Skip flow uses actions/cache which needs Node
    if has_skip_flow {
        return true;
    }

    // Download artifact step needs Node
    if has_download_step {
        return true;
    }

    // Package cache steps use actions/cache
    if !package_cache_steps.is_empty() {
        return true;
    }

    // Check user steps for Node-requiring actions
    for step in &job.steps {
        if let Some(step_type) = &step.step_type
            && step_requires_node(step_type)
        {
            return true;
        }
    }

    false
}

pub(crate) fn determine_runner(image: &str) -> (Option<Value>, Option<Value>) {
    if image.trim().is_empty() {
        return (Some(Value::String("ubuntu-latest".into())), None);
    }

    if image.trim().starts_with("${{") {
        return (Some(Value::String(image.to_string())), None);
    }

    // A runner label (`ubuntu-latest`, `macos-15`) never contains `:` or `/`; an image such as
    // `ubuntu:24.04` does, and runs in a container on the default runner.
    let is_runner_label = !image.contains(':') && !image.contains('/');
    if is_runner_label
        && (image.starts_with("ubuntu")
            || image.starts_with("macos")
            || image.starts_with("windows"))
    {
        return (Some(Value::String(image.to_string())), None);
    }

    let mut container = Mapping::new();
    container.insert(
        Value::String("image".into()),
        Value::String(image.to_string()),
    );
    (
        Some(Value::String("ubuntu-latest".into())),
        Some(Value::Mapping(container)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runner_labels_become_runs_on_and_images_become_containers() {
        let (runs_on, container) = determine_runner("ubuntu-24.04");
        assert_eq!(runs_on, Some(Value::String("ubuntu-24.04".into())));
        assert_eq!(container, None);

        let (runs_on, container) = determine_runner("ubuntu:24.04");
        assert_eq!(runs_on, Some(Value::String("ubuntu-latest".into())));
        let container = container.expect("an image runs in a container");
        assert_eq!(
            container.get("image"),
            Some(&Value::String("ubuntu:24.04".into()))
        );
    }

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
        let rendered = render_job(&job, "ci", true).unwrap();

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
