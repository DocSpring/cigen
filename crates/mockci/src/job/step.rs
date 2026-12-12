//! Runs one run or uses step, in the foreground or the background.

use super::state::State;
use super::{JobContext, background, interrupt};
use crate::actions;
use crate::expr::{self, Value};
use crate::interrupt::Interruption;
use crate::report::Outcome;
use crate::shell;
use crate::workflow::{Job, Step};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// What a step left when it finished: applied to the job at once, or, for a background step,
/// at the `wait` that includes it.
pub(super) struct Ran {
    pub(super) success: bool,
    pub(super) log: String,
    pub(super) outputs: BTreeMap<String, String>,
    pub(super) env: BTreeMap<String, String>,
    pub(super) path: Vec<String>,
    /// It was still running when it was told to stop, and was stopped.
    pub(super) killed: bool,
    /// A run step's process group, for the job to kill when it ends.
    pub(super) group: Option<u32>,
    /// A local composite action's own steps, for the job's report.
    pub(super) inner: Vec<crate::report::StepReport>,
}

/// Runs `step`, a run or uses step: in the foreground, or in the background when its
/// `background:` says so or `in_group` (a step of a `parallel:` group).
pub(crate) fn run_or_start(
    ctx: &JobContext,
    job: &Job,
    step: &Step,
    github: &Value,
    needs: &Value,
    state: &mut State,
    in_group: bool,
) -> Result<()> {
    let name = step.display_name();
    let scope = state.scope(ctx, github, needs, &BTreeMap::new());
    if !expr::evaluate_condition(step.condition.as_deref(), &scope)? {
        let inner = match &step.uses {
            Some(uses) if crate::local_action::is_local(uses) => {
                crate::local_action::skipped_steps(uses, ctx, &name)
            }
            _ => Vec::new(),
        };
        state.record(
            step,
            name,
            Outcome::Skipped,
            Outcome::Skipped,
            String::new(),
            BTreeMap::new(),
        );
        state.reports.extend(inner);
        return Ok(());
    }
    // Only a step that starts can be stopped: one its `if` skips never runs, and the run then
    // fails, saying the interruption never happened.
    let interruption = ctx
        .interrupt
        .filter(|(at, _)| !state.cancelled && *at == name)
        .map(|(_, kind)| kind);
    // A background step's own `timeout-minutes` runs out beside the steps after it, so it
    // starts, and fails at its wait; any other interruption stops the job here.
    let own_timeout = interruption == Some(Interruption::TimeOut)
        && step.timeout_minutes.is_some()
        && (in_group || step.background.is_some());
    if let Some(kind) = interruption.filter(|_| !own_timeout) {
        interrupt::interrupt(job, step, name, kind, state);
        return Ok(());
    }
    let step_env = step
        .env
        .iter()
        .map(|(k, v)| Ok((k.clone(), expr::interpolate(v, &scope)?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let scope = state.scope(ctx, github, needs, &step_env);
    let name = expr::interpolate(&name, &scope)?;
    let in_background = in_group
        || match &step.background {
            Some(text) => expr::interpolate(text, &scope)?.trim() == "true",
            None => false,
        };
    if in_background {
        // It runs at the wait that includes it, with the job as it is now.
        background::start(ctx, step, name, scope, step_env, state, own_timeout)?;
        return Ok(());
    }
    if let Some(kind) = interruption {
        // Its `background:` expression said `false`: a foreground step timing out.
        interrupt::interrupt(job, step, name, kind, state);
        return Ok(());
    }
    let mut env = state.defaults.clone();
    env.extend(state.env.clone());
    let path = state.path.clone();
    let ran = execute(
        ctx,
        job,
        step,
        &name,
        &scope,
        step_env,
        env,
        &path,
        &mut state.posts,
        None,
    )?;
    finish(step, name, ran, state);
    Ok(())
}

/// Runs a run or uses step's work, with `env` (the runner's defaults and the job's `env`, before
/// the step's own) and `path` as the job had them when the step started. An action's post step
/// goes on `posts`. A run step still running at `stop` is stopped.
#[allow(clippy::too_many_arguments)]
pub(super) fn execute(
    ctx: &JobContext,
    job: &Job,
    step: &Step,
    name: &str,
    scope: &expr::Scope,
    step_env: BTreeMap<String, String>,
    mut env: BTreeMap<String, String>,
    path: &[String],
    posts: &mut Vec<(String, crate::actions::PostStep)>,
    stop: Option<shell::Stop>,
) -> Result<Ran> {
    if let Some(uses) = &step.uses {
        let with = step
            .with
            .iter()
            .map(|(k, v)| Ok((k.clone(), expr::interpolate(v, scope)?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let result = if crate::local_action::is_local(uses) {
            let mut env = env.clone();
            env.extend(step_env.clone());
            let caller = crate::local_action::Caller {
                ctx,
                scope,
                env: &env,
                path,
                name,
            };
            crate::local_action::run(uses, &with, &caller)?
        } else {
            actions::run(uses, &with, ctx)?
        };
        if let Some(post) = result.post {
            posts.push((name.to_string(), post));
        }
        return Ok(Ran {
            success: result.success,
            log: result.log,
            outputs: result.outputs,
            env: result.env,
            path: result.path,
            killed: false,
            group: None,
            inner: result.steps,
        });
    }
    let script = expr::interpolate(step.run.as_deref().unwrap_or_default(), scope)?;
    env.extend(step_env);
    // The step's own, interpolated; else the job's `defaults.run`, which holds none.
    let cwd = match (&step.working_directory, &job.working_directory) {
        (Some(dir), _) => ctx.workspace.join(expr::interpolate(dir, scope)?),
        (None, Some(dir)) => ctx.workspace.join(dir),
        (None, None) => ctx.workspace.clone(),
    };
    let mut shell = step.shell.as_deref().or(job.shell.as_deref());
    if shell.is_none() && job.container.is_some() {
        // The runner runs it as `sh -e {0}` in the container, not bash (`ScriptHandler.cs`).
        shell = Some("sh");
    }
    if shell.is_none() && job.runner_os() == "Windows" {
        // GitHub runs it with PowerShell there, which mockci can't.
        bail!(
            "step `{name}` of job `{}` has no `shell:` on a Windows runner, where GitHub runs it with PowerShell; mockci runs only `shell: bash` (Git Bash) there",
            job.id
        );
    }
    let result = shell::run(&script, shell, &cwd, &env, path, &ctx.temp, stop)?;
    Ok(Ran {
        success: result.success,
        log: result.log,
        outputs: result.outputs,
        env: result.env,
        path: result.path,
        killed: result.killed,
        group: result.group,
        inner: Vec::new(),
    })
}

/// Applies a finished step's result to the job: its environment, `PATH` and outputs, and its
/// failure unless `continue-on-error` says otherwise.
fn finish(step: &Step, name: String, ran: Ran, state: &mut State) {
    state.groups.add(ran.group);
    state.env.extend(ran.env);
    state.path.extend(ran.path);
    let outcome = if ran.success {
        Outcome::Success
    } else {
        Outcome::Failure
    };
    let conclusion = if !ran.success && step.continue_on_error {
        Outcome::Success
    } else {
        outcome
    };
    if conclusion == Outcome::Failure {
        state.failed = true;
    }
    state.record(step, name, outcome, conclusion, ran.log, ran.outputs);
    state.reports.extend(ran.inner);
}
