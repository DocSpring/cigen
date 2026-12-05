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
use crate::steps::{apply_condition, apply_step_condition};
use crate::user_steps::render_steps;
use crate::yaml::{map_from_string_map, parse_yaml_value};
use anyhow::Context as _;
use cigen::plugin::protocol::*;
use serde_yaml::{Mapping, Value};

mod install;
pub(crate) use install::{cigen_from, install_job};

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
        mapping.insert(PLAN_JOB.into(), Value::Mapping(planning.plan_job(context)?));
    }
    for job in jobs {
        let rendered = render_job(
            job,
            context,
            cigen_from(job, jobs, install_job),
            planning.as_ref(),
        )?;
        mapping.insert(Value::String(job.id.clone()), Value::Mapping(rendered));
    }
    if let Some(planning) = &planning {
        mapping.insert(
            planning.gate_name().into(),
            Value::Mapping(planning.gate_job(context)?),
        );
    }
    Ok(mapping)
}

/// Renders `job`. `cigen_from` is the install job it takes cigen from and waits for
/// (`cigen_from()`), if any.
pub(crate) fn render_job(
    job: &JobDefinition,
    context: &Context,
    cigen_from: Option<&str>,
    planning: Option<&Planning>,
) -> anyhow::Result<Mapping> {
    if job.extra.contains_key("uses") {
        return reusable_caller(job, planning);
    }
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
            let merged = merge_container(job, container_value, job_map.get("container"))?;
            job_map.insert(Value::String("container".into()), merged);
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

    // A job that takes cigen from the install job waits for it.
    if let Some(builder) = cigen_from {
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
    let has_download_step = cigen_from.is_some();
    let user_steps = render_steps(&job.steps, context, &mut Vec::new())
        .with_context(|| format!("job '{}'", job.id))?;
    let needs_node_runtime =
        job_needs_node_runtime(&user_steps, skip_flow.is_some(), has_download_step);

    let skip_condition = skip_flow.as_ref().map(|flow| flow.condition.as_str());

    let mut steps: Vec<Value> = Vec::new();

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
        // Only a job with modules can have a loose Node version.
        let node_releases = (!job.modules_digest.is_empty()).then(|| {
            format!(
                "${{{{ needs.{PLAN_JOB}.outputs.node_releases_{} }}}}",
                job.id
            )
        });
        steps.push(Value::Mapping(with_shell(
            shell,
            compute_hash_step(
                &job.config_id,
                &context.config_flag,
                &job.modules_digest,
                &matrix,
                Some(&expect),
                node_releases.as_deref(),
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

    // A background step that fails fails the job only at the next `wait`, or at GitHub's own
    // `wait-all` after the last step, so a pass recorded before then could hide its failure.
    // Anything but a literal `false` (an expression) may run in the background.
    let background = user_steps.iter().any(|step| {
        step.get("background")
            .is_some_and(|value| *value != Value::Bool(false))
    });

    // PHASE 4: User-defined steps (only if not skipped)
    for mut rendered in user_steps {
        if let Some(condition) = skip_condition {
            apply_step_condition(&mut rendered, condition);
        }
        steps.push(Value::Mapping(rendered));
    }

    if background && (skip_flow.is_some() || planned) {
        steps.push(Value::Mapping(wait_for_background_steps()));
    }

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

/// The container a job runs in when its `image:` is a container image: that image, with the
/// other keys of its `github: { container }` (`options`, `env`, `ports`, `volumes`,
/// `credentials`), which cigen passes through. The two must name the same image if both do.
fn merge_container(
    job: &JobDefinition,
    generated: Value,
    given: Option<&Value>,
) -> anyhow::Result<Value> {
    let conflict = |other: &str| {
        anyhow::anyhow!(
            "job `{}` has `image: {}` and `github: {{ container: {{ image: {other} }} }}`: keep one, or make them the same image",
            job.id,
            job.image
        )
    };
    match given {
        None => Ok(generated),
        Some(Value::String(image)) if *image == job.image => Ok(generated),
        Some(Value::String(image)) => Err(conflict(image)),
        Some(Value::Mapping(given)) => {
            match given.get("image") {
                Some(Value::String(image)) if *image != job.image => return Err(conflict(image)),
                Some(Value::String(_)) | None => {}
                Some(other) => return Err(conflict(&format!("{other:?}"))),
            }
            let Value::Mapping(mut merged) = generated else {
                anyhow::bail!(
                    "the generated container for job `{}` isn't a mapping",
                    job.id
                );
            };
            for (key, value) in given {
                if key.as_str() != Some("image") {
                    merged.insert(key.clone(), value.clone());
                }
            }
            Ok(Value::Mapping(merged))
        }
        Some(other) => anyhow::bail!(
            "job `{}`'s `github: {{ container }}` must be an image name or a mapping, found {other:?}",
            job.id
        ),
    }
}

/// A job that calls a reusable workflow (`github: { uses }`): GitHub refuses `runs-on` and
/// `steps` on it, so it's its `github:` keys and `needs` and nothing else. It has no inputs (the
/// config check refuses them), so it never skips and the planner never plans it; under the
/// planner it's guarded like any job it doesn't plan.
fn reusable_caller(job: &JobDefinition, planning: Option<&Planning>) -> anyhow::Result<Mapping> {
    let mut job_map = Mapping::new();
    for (key, value_yaml) in &job.extra {
        job_map.insert(Value::String(key.clone()), parse_yaml_value(value_yaml));
    }
    if !job.needs.is_empty() {
        job_map.insert(
            Value::String("needs".into()),
            Value::Sequence(job.needs.iter().cloned().map(Value::String).collect()),
        );
    }
    if let Some(planning) = planning {
        planning.guard(job, &mut job_map)?;
    }
    Ok(job_map)
}

/// `wait-all`, before a job records its pass: it fails if any background step failed.
fn wait_for_background_steps() -> Mapping {
    let mut step = Mapping::new();
    step.insert(
        "name".into(),
        "Wait for background steps before recording the pass".into(),
    );
    step.insert("wait-all".into(), Value::Null);
    step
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
mod planner_tests;
#[cfg(test)]
mod tests;
