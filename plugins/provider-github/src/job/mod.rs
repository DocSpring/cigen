//! Renders one job: its runner, `needs`, environment and steps, wrapped in the skip flow when
//! the job declares inputs.
use crate::context::{Context, Install};
use crate::hash_step::compute_hash_step;
use crate::install::{download_cigen_step, install_release_step, prepare_cigen_step};
use crate::planner::{PASSED, PLAN_JOB, Planning};
use crate::runner::{determine_runner, job_needs_node_runtime, runner_oses};
use crate::services::add_services;
use crate::setup::{build_checkout_step, install_node_runtime_step};
use crate::skip::{Matrix, build_skip_flow};
use crate::steps::apply_condition;
use crate::user_steps::render_steps;
use crate::yaml::{map_from_string_map, parse_yaml_value};
use anyhow::{Context as _, bail};
use cigen::plugin::protocol::*;
use cigen::schema::RunnerOs;
use serde_yaml::{Mapping, Value};

/// The workflow's `cigen_install` job, which builds the cigen its other jobs use, if it has one.
pub(crate) fn install_job<'a>(
    jobs: &'a [JobDefinition],
    context: &Context,
) -> anyhow::Result<Option<&'a str>> {
    // `cigen_install` names the job's config id (`tools/build`); the workflow uses the name it's
    // generated as (`build`).
    Ok(match &context.install {
        Install::Job(id) if let Some(builder) = jobs.iter().find(|job| &job.config_id == id) => {
            // A job that checks its inputs runs cigen in its hash step.
            if let Some(job) = jobs
                .iter()
                .find(|job| job.skip_flow && job.id != builder.id && !can_run_build(job, builder))
            {
                bail!("{}", cant_run_build(job, builder, id));
            }
            Some(builder.id.as_str())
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

/// The one OS every run of `job` is on, if there is one and cigen can tell.
fn one_os(job: &JobDefinition) -> Option<RunnerOs> {
    let oses = runner_oses(job);
    let first = *oses.first()?;
    oses.iter().all(|os| *os == first).then_some(first)?
}

/// Whether every run of `job` can run the cigen `builder` builds: each is on the builder's OS.
/// When cigen can't tell the builder's OS (an expression for its runner), every job counts.
fn can_run_build(job: &JobDefinition, builder: &JobDefinition) -> bool {
    let Some(built) = one_os(builder) else {
        return true;
    };
    runner_oses(job).iter().all(|os| *os == Some(built))
}

/// The error for a job that checks its inputs but can't run the install job's build. It names
/// the job as the config does (`test`, not a matrix instance's `test-windows`).
fn cant_run_build(job: &JobDefinition, builder: &JobDefinition, id: &str) -> String {
    let name = if job.config_id.is_empty() {
        &job.id
    } else {
        &job.config_id
    };
    let built = one_os(builder).map_or("its OS", RunnerOs::name);
    let fix =
        "or remove `cigen_install` so that every job installs the cigen release for its own runner";
    match runner_oses(job)
        .into_iter()
        .find(|os| *os != one_os(builder))
    {
        Some(Some(os)) => format!(
            "job '{name}' runs on {} and checks its inputs, but the `cigen_install` job '{id}' builds cigen on {built}, which a {} runner can't run. Either remove its `inputs` (it then runs on every commit), {fix}.",
            os.name(),
            os.name()
        ),
        _ => format!(
            "job '{name}' checks its inputs, but its runner is an expression cigen can't resolve, so it can't tell whether the job can run the cigen the `cigen_install` job '{id}' builds on {built}. Give it a runner label (or a matrix that lists its runners), remove its `inputs` (it then runs on every commit), {fix}."
        ),
    }
}

/// The install job `job` takes cigen from and waits for: the workflow's install job, unless
/// `job` is that job, or a run of it is on another OS (`can_run_build`), since it couldn't run
/// that build. Such a job gets no cigen; one that checks its inputs is an error (`install_job`).
pub(crate) fn cigen_from<'a>(
    job: &JobDefinition,
    jobs: &[JobDefinition],
    install_job: Option<&'a str>,
) -> Option<&'a str> {
    let install = install_job?;
    let builder = jobs.iter().find(|builder| builder.id == install)?;
    (job.id != install && can_run_build(job, builder)).then_some(install)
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
            Value::Mapping(planning.gate_job()),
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
    for mut rendered in user_steps {
        if let Some(condition) = skip_condition {
            apply_condition(&mut rendered, condition);
        }
        steps.push(Value::Mapping(rendered));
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
