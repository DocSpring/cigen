//! Renders one job: its runner, `needs`, environment and steps, wrapped in the skip flow when
//! the job declares inputs.
use crate::context::{Context, Install};
use crate::hash_step::compute_hash_step;
use crate::install::{download_cigen_step, install_release_step, prepare_cigen_step};
use crate::planner::{PASSED, PLAN_JOB, Planning};
use crate::runner::{determine_runner, job_needs_node_runtime};
use crate::services::add_services;
use crate::setup::{build_checkout_step, install_node_runtime_step};
use crate::skip::{Matrix, build_skip_flow};
use crate::steps::apply_condition;
use crate::user_steps::render_steps;
use crate::yaml::{map_from_string_map, parse_yaml_value};
use anyhow::{Context as _, bail};
use cigen::plugin::protocol::*;
use serde_yaml::{Mapping, Value};

/// The workflow's `cigen_install` job, which builds the cigen its other jobs use, if it has one.
pub(crate) fn install_job<'a>(
    jobs: &'a [JobDefinition],
    context: &Context,
) -> anyhow::Result<Option<&'a str>> {
    // `cigen_install` names the job's config id (`tools/build`); the workflow uses the name it's
    // generated as (`build`).
    Ok(match &context.install {
        Install::Job(id) if let Some(job) = jobs.iter().find(|job| &job.config_id == id) => {
            Some(job.id.as_str())
        }
        Install::Job(id) => {
            if let Some(job) = jobs.iter().find(|job| !job.source_files.is_empty()) {
                bail!(
                    "job '{}' needs cigen to check its inputs, but the `cigen_install` job '{id}' is in another workflow. Jobs take cigen from the install job in their own workflow.",
                    job.id
                );
            }
            None
        }
        Install::Release { .. } => None,
    })
}

/// The workflow's jobs, with the planner and gate jobs when the planner plans any (the gate
/// named `gate`).
pub(crate) fn build_jobs_mapping(
    jobs: &[JobDefinition],
    context: &Context,
    gate: String,
) -> anyhow::Result<Mapping> {
    let install_job = install_job(jobs, context)?;
    let planning = Planning::new(jobs, install_job, gate)?;
    let mut mapping = Mapping::new();
    if let Some(planning) = &planning {
        let mut plan = planning.plan_job(context)?;
        pin_steps(&mut plan, context);
        mapping.insert(PLAN_JOB.into(), Value::Mapping(plan));
    }
    for job in jobs {
        let rendered = render_job(job, context, install_job, planning.as_ref())?;
        mapping.insert(Value::String(job.id.clone()), Value::Mapping(rendered));
    }
    if let Some(planning) = &planning {
        let mut gate = planning.gate_job();
        pin_steps(&mut gate, context);
        mapping.insert(planning.gate_name().into(), Value::Mapping(gate));
    }
    Ok(mapping)
}

/// Starts every `run:` step of the planner or the gate (all of them cigen's) in the workspace
/// root, when the workflow sets a default working directory.
fn pin_steps(job: &mut Mapping, context: &Context) {
    if !context.workflow_working_directory {
        return;
    }
    if let Some(Value::Sequence(steps)) = job.get_mut("steps") {
        for step in steps.iter_mut().filter_map(Value::as_mapping_mut) {
            crate::working_directory::pin_to_workspace(step);
        }
    }
}

pub(crate) fn render_job(
    job: &JobDefinition,
    context: &Context,
    install_job: Option<&str>,
    planning: Option<&Planning>,
) -> anyhow::Result<Mapping> {
    let mut job_map = Mapping::new();
    // A planned job is looked up by the planner and recorded by the gate: it only hashes.
    let planned = planning.is_some_and(|planning| planning.is_planned(&job.id));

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

    // A container job runs a step with no `shell:` with `sh` in the container, and `shell: bash`
    // there fails where the image has no bash, so its steps keep GitHub's default.
    let shell = if job_map.contains_key("container") {
        None
    } else {
        Some("bash")
    };

    if !job.needs.is_empty() {
        job_map.insert(
            Value::String("needs".into()),
            Value::Sequence(job.needs.iter().cloned().map(Value::String).collect()),
        );
    }

    // Every other job in the workflow needs the job that builds cigen.
    if let Some(builder) = install_job
        && job.id != builder
    {
        let needs_key = Value::String("needs".into());
        match job_map.get_mut(&needs_key) {
            Some(Value::Sequence(seq)) => {
                if !seq
                    .iter()
                    .any(|value| matches!(value, Value::String(s) if s == builder))
                {
                    seq.push(Value::String(builder.into()));
                }
            }
            _ => {
                job_map.insert(
                    needs_key,
                    Value::Sequence(vec![Value::String(builder.into())]),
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

    // The core decides which jobs get a skip flow (`cigen::skip_flow`), so `cigen replay` counts
    // a skip only where this provider generates one.
    let is_builder_job = install_job == Some(job.id.as_str());
    let matrix = if !job.matrix_entry.is_empty() {
        Matrix::Entry(job.matrix_entry.clone())
    } else if job.extra.contains_key("strategy") {
        Matrix::Provider
    } else {
        Matrix::None
    };
    let skip_flow = if !job.skip_flow || planned {
        None
    } else {
        Some(build_skip_flow(
            &job.id,
            &job.config_id,
            &context.config_flag,
            &job.modules_digest,
            &matrix,
        ))
    };

    // Check what dependencies are actually needed
    let has_download_step = install_job.is_some() && !is_builder_job;
    let user_steps = render_steps(&job.steps, context, &mut Vec::new())
        .with_context(|| format!("job '{}'", job.id))?;
    let needs_node_runtime =
        job_needs_node_runtime(&user_steps, skip_flow.is_some(), has_download_step);

    let skip_condition = skip_flow.as_ref().map(|flow| flow.condition.as_str());

    let mut steps: Vec<Value> = Vec::new();
    // Steps cigen generates start in the workspace root when a default working directory would
    // move them (`working_directory.rs`); the user's steps, kept apart here, don't.
    let pin =
        context.workflow_working_directory || crate::working_directory::sets_default(&job_map);
    let mut user_range = 0..0;

    // PHASE 1: Minimal setup for skip check (checkout + cigen binary)
    let checkout_step = build_checkout_step(job);
    steps.push(Value::Mapping(checkout_step));

    // cigen on PATH: from the install job's artifact (for every job, whose steps may run it), or
    // the release that generated the workflow (for jobs that check their inputs).
    if has_download_step {
        steps.push(Value::Mapping(with_shell(shell, download_cigen_step())));
        steps.push(Value::Mapping(with_shell(shell, prepare_cigen_step())));
    } else if (skip_flow.is_some() || planned)
        && let Install::Release { version } = &context.install
    {
        steps.push(Value::Mapping(with_shell(
            shell,
            install_release_step(version),
        )));
    }

    // PHASE 2: Skip check (before installing any heavy dependencies)
    if let Some(flow) = &skip_flow {
        steps.push(Value::Mapping(with_shell(shell, flow.compute_step.clone())));
        steps.push(Value::Mapping(flow.restore_step.clone()));
        steps.push(Value::Mapping(with_shell(shell, flow.skip_step.clone())));
    }
    if planned {
        let expect = format!("${{{{ needs.{PLAN_JOB}.outputs.hash_{} }}}}", job.id);
        steps.push(Value::Mapping(with_shell(
            shell,
            compute_hash_step(
                &job.config_id,
                &context.config_flag,
                &job.modules_digest,
                &matrix,
                Some(&expect),
            ),
        )));
    }

    // PHASE 3: Dependencies (only if not skipped)
    // Node runtime for actions (only when needed and not skipped)
    if needs_node_runtime {
        let mut node_step = install_node_runtime_step();
        if let Some(condition) = skip_condition {
            apply_condition(&mut node_step, condition);
        }
        steps.push(Value::Mapping(with_shell(shell, node_step)));
    }

    // PHASE 4: User-defined steps (only if not skipped)
    user_range.start = steps.len();
    for mut rendered in user_steps {
        if let Some(condition) = skip_condition {
            apply_condition(&mut rendered, condition);
        }
        steps.push(Value::Mapping(rendered));
    }
    user_range.end = steps.len();

    // PHASE 5: Record completion (only if not skipped)
    if let Some(flow) = skip_flow {
        steps.push(Value::Mapping(with_shell(shell, flow.record_step)));
        steps.push(Value::Mapping(flow.save_step));
    }

    // PHASE 6: A planned job says it passed, for the gate to record (only if every step
    // succeeded: `continue-on-error` on the job hides a failure from the gate's `needs`).
    if planned {
        steps.push(Value::Mapping(with_shell(shell, passed_step())));
    }

    if pin {
        for (index, step) in steps.iter_mut().enumerate() {
            if let Value::Mapping(step) = step
                && !user_range.contains(&index)
            {
                crate::working_directory::pin_to_workspace(step);
            }
        }
    }
    job_map.insert(Value::String("steps".into()), Value::Sequence(steps));
    if let Some(planning) = planning {
        if planned {
            planning.plan(job, &mut job_map)?;
        } else {
            planning.guard(job, &mut job_map)?;
        }
    }

    Ok(job_map)
}

/// A planned job's last step: sets `cigen_passed=true` only when every step before it succeeded.
fn passed_step() -> Mapping {
    let mut step = Mapping::new();
    step.insert("name".into(), "Mark the job passed".into());
    step.insert("id".into(), PASSED.into());
    step.insert("if".into(), "${{ success() }}".into());
    step.insert(
        "run".into(),
        Value::String(format!("echo \"{PASSED}=true\" >> \"$GITHUB_OUTPUT\"\n")),
    );
    step
}

/// `step` with `shell:` if it's a run step and there is one. GitHub runs a step without
/// `shell:` with PowerShell on Windows runners (Git Bash is `bash` there), and bash already on
/// Linux and macOS, so every step cigen writes says `shell: bash`, except in a container job.
fn with_shell(shell: Option<&str>, mut step: Mapping) -> Mapping {
    if let Some(shell) = shell
        && step.contains_key("run")
    {
        step.insert(Value::String("shell".into()), Value::String(shell.into()));
    }
    step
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
            install: crate::context::Install::Job("build_cigen".into()),
            workflow_working_directory: false,
        };
        let rendered = render_job(&job, &context, Some("build_cigen"), None).unwrap();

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
