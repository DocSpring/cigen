//! Renders one job: its runner, `needs`, environment and steps, wrapped in the skip flow when
//! the job declares inputs.
use crate::context::{Context, Install};
use crate::hash_step::HashStep;
use crate::install::{download_cigen_step, install_release_step, prepare_cigen_step};
use crate::planner::{PLAN_JOB, Planning};
use crate::runner::{determine_runner, job_needs_node_runtime};
use crate::runs_on::RunsOn;
use crate::scripts::step_scripts;
use crate::services::add_services;
use crate::setup::{build_checkout_step, install_node_runtime_step};
use crate::skip::{Matrix, build_skip_flow};
use crate::steps::{apply_condition, apply_step_condition};
use crate::user_steps::{flat_steps, render_steps};
use crate::yaml::{map_from_string_map, parse_yaml_value};
use anyhow::Context as _;
use cigen::plugin::protocol::*;
use serde_yaml::{Mapping, Value};

mod caller;
mod cigen_steps;
mod container;
mod install;
mod mapping;
use caller::reusable_caller;
use cigen::planning::condition::{configured_condition, decides_itself};
use cigen_steps::{passed_step, wait_for_background_steps, with_shell};
use container::merge_container;
pub(crate) use install::{cigen_from, install_job};
pub(crate) use mapping::build_jobs_mapping;

/// Renders `job`, one of the workflow's `jobs`. `cigen_from` is the install job it takes cigen
/// from and waits for (`cigen_from()`), if any.
pub(crate) fn render_job(
    job: &JobDefinition,
    context: &Context,
    jobs: &[JobDefinition],
    cigen_from: Option<&str>,
    planning: Option<&Planning>,
    resolved_runners: &RunsOn,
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

    // A `runs-on` of the job's own (a self-hosted runner) replaces only the runner: a container
    // `image:` still runs as the job's container, as its hash covers that image.
    let runs_on_key = Value::String("runs-on".into());
    let (runs_on, container) = determine_runner(&job.image, &job.default_runs_on);
    if !job_map.contains_key(&runs_on_key)
        && let Some(runs_on_value) = runs_on
    {
        job_map.insert(runs_on_key.clone(), runs_on_value);
    }
    if let Some(container_value) = container {
        let merged = merge_container(job, container_value, job_map.get("container"))?;
        job_map.insert(Value::String("container".into()), merged);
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
    // Where its steps find cigen's scripts: the shared files, or inline.
    let scripts = step_scripts(job);
    // A planned GitHub matrix is looked up and recorded as one unit, and each entry still checks
    // its own pass in the job (`cigen::planning::matrix`).
    let planned_matrix = planned && matrix == Matrix::Provider;
    let skip_flow = if !job.skip_flow || (planned && !planned_matrix) {
        None
    } else {
        let mut flow = build_skip_flow(
            &job.id,
            scripts,
            &job.config_id,
            &context.config_flag,
            &job.modules_digest,
            &matrix,
            resolved_runners,
        );
        if configured_condition(job)?.is_some_and(|own| decides_itself(&own)) {
            let behind_one = crate::artifacts::needs_of(job, jobs)
                .into_iter()
                .any(|need| {
                    configured_condition(need)
                        .ok()
                        .flatten()
                        .is_some_and(|own| decides_itself(&own))
                });
            if behind_one {
                flow.never_record();
            } else {
                flow.record_only_when_needs_succeeded();
            }
        }
        crate::producers::guard_record(&mut flow, job, jobs, planning);
        Some(flow)
    };

    // Check what dependencies are actually needed
    let has_download_step = cigen_from.is_some();
    let user_steps = render_steps(&job.steps, context, &mut Vec::new())
        .with_context(|| format!("job '{}'", job.id))?;
    let running: Vec<Mapping> = flat_steps(&user_steps).cloned().collect();
    // Only under `act`, and only when the config asks: GitHub's runners provide Node to actions.
    let needs_node_runtime = context.act_node
        && job_needs_node_runtime(&running, skip_flow.is_some(), has_download_step);

    let skip_condition = skip_flow.as_ref().map(|flow| flow.condition.as_str());

    let mut steps: Vec<Value> = Vec::new();
    // Steps cigen generates start in the workspace root when a default working directory would
    // move them (`working_directory.rs`); the user's steps, kept apart here, don't.
    let pin =
        context.workflow_working_directory || crate::working_directory::sets_default(&job_map);
    let mut user_range = 0..0;

    // A job that states its platform fails first thing on any other, before it can pass and
    // record a pass under the stated platform's hash.
    if let Some(step) = crate::runs_on::platform_check_step(job) {
        steps.push(Value::Mapping(with_shell(shell, step)));
    }

    // PHASE 1: Minimal setup for skip check (checkout + cigen binary)
    let checkout_step = build_checkout_step(job);
    steps.push(Value::Mapping(checkout_step));

    // cigen on PATH: from the install job's artifact (for every job, whose steps may run it), or
    // the release that generated the workflow (for jobs that check their inputs).
    if has_download_step {
        steps.push(Value::Mapping(with_shell(shell, download_cigen_step())));
        steps.push(Value::Mapping(with_shell(
            shell,
            prepare_cigen_step(scripts),
        )));
    } else if (skip_flow.is_some() || planned)
        && let Install::Release { version } = &context.install
    {
        steps.push(Value::Mapping(with_shell(
            shell,
            install_release_step(version, scripts),
        )));
    }

    // PHASE 2: Skip check (before installing any heavy dependencies)
    let mut planned_hash = None;
    if planned {
        let output = |name: &str| format!("${{{{ needs.{PLAN_JOB}.outputs.{name}_{} }}}}", job.id);
        let expect = output("hash");
        // Only a job with modules can have a loose Node version.
        let node_releases = (!job.modules_digest.is_empty()).then(|| output("node_releases"));
        // A job whose hash meets a module may resolve a Rust channel, and one whose hash meets
        // an action's tag or branch resolves its commit: its plan hands it both.
        let rust_channels = planning
            .is_some_and(|planning| planning.hashes_modules(job))
            .then(|| output("rust_channels"));
        let action_refs = planning
            .is_some_and(|planning| planning.resolves_action_refs(job))
            .then(|| output("action_refs"));
        let step = HashStep {
            config_id: &job.config_id,
            config_flag: &context.config_flag,
            modules_digest: &job.modules_digest,
            matrix: &matrix,
            expect: Some(&expect),
            node_releases: node_releases.as_deref(),
            rust_channels: rust_channels.as_deref(),
            runs_on: resolved_runners,
            action_refs: action_refs.as_deref(),
            unit: planned_matrix,
        };
        planned_hash = Some(step.render());
    }
    if let Some(flow) = &skip_flow {
        // A planned matrix's entries hash once: the entry's hash for its own pass, and the
        // unit's, checked against the plan's, for the gate.
        let compute = match &planned_hash {
            Some(step) if planned_matrix => step.clone(),
            _ => flow.compute_step.clone(),
        };
        steps.push(Value::Mapping(with_shell(shell, compute)));
        steps.push(Value::Mapping(flow.restore_step.clone()));
        steps.push(Value::Mapping(with_shell(shell, flow.skip_step.clone())));
    } else if let Some(step) = planned_hash {
        steps.push(Value::Mapping(with_shell(shell, step)));
    }

    // PHASE 3: Dependencies (only if not skipped)
    // Node runtime for actions (only when needed and not skipped)
    if needs_node_runtime {
        let mut node_step = install_node_runtime_step(scripts);
        if let Some(condition) = skip_condition {
            apply_condition(&mut node_step, condition);
        }
        steps.push(Value::Mapping(with_shell(shell, node_step)));
    }

    // A background step that fails fails the job only at the next `wait`, or at GitHub's own
    // `wait-all` after the last step, so a pass recorded before then could hide its failure.
    // Anything but a literal `false` (an expression) may run in the background.
    let background = running.iter().any(|step| {
        step.get("background")
            .is_some_and(|value| *value != Value::Bool(false))
    });

    // PHASE 4: User-defined steps (only if not skipped)
    user_range.start = steps.len();
    for mut rendered in user_steps {
        if let Some(condition) = skip_condition {
            apply_step_condition(&mut rendered, condition);
        }
        steps.push(Value::Mapping(rendered));
    }
    user_range.end = steps.len();

    if background && (skip_flow.is_some() || planned) {
        steps.push(Value::Mapping(wait_for_background_steps()));
    }

    // PHASE 5: Record completion (only if not skipped)
    if let Some(flow) = skip_flow {
        crate::producers::add_ran_output(job, &flow, &mut job_map, jobs, planning)?;
        steps.push(Value::Mapping(with_shell(shell, flow.record_step)));
        steps.push(Value::Mapping(flow.save_step));
    }

    // PHASE 6: A planned job says it passed, for the gate to record (only if every step
    // succeeded: `continue-on-error` on the job hides a failure from the gate's `needs`).
    if planned {
        // Its Rust toolchains, and the action refs its plan handed it, must be what it hashed.
        let checked = !job.modules_digest.is_empty()
            || planning.is_some_and(|planning| planning.resolves_action_refs(job));
        steps.push(Value::Mapping(with_shell(shell, passed_step(checked))));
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

#[cfg(test)]
mod planner_tests;
#[cfg(test)]
mod tests;
