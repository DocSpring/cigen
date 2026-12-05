//! Runs one job: its steps in order with GitHub's `if:`, `continue-on-error`, outputs and
//! environment rules, then the post steps actions left behind.

mod interrupt;
mod state;

use crate::actions::{self, PostStep};
use crate::event::Event;
use crate::expr::{self, Value};
use crate::interrupt::Interruption;
use crate::job_env;
use crate::report::{JobReport, Outcome, StepReport};
use crate::shell;
use crate::sim::Simulator;
use crate::workflow::{Job, Step, Workflow};
use anyhow::{Context, Result, bail};
use state::State;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct JobContext<'a> {
    pub sim: &'a Simulator,
    pub event: &'a Event,
    /// The workflow file's path, as `job_workflow_ref` names it.
    pub workflow_path: &'a str,
    pub run_id: i64,
    /// `github.run_attempt`: 1, then one more for each re-run.
    pub attempt: u32,
    pub job_row: i64,
    pub workspace: PathBuf,
    pub temp: PathBuf,
    /// The job's `HOME`, empty at the start of every job like a fresh hosted runner's.
    pub home: PathBuf,
    /// The step (by name) during which the run is cancelled or times out, if it's in this job.
    pub interrupt: Option<(&'a str, Interruption)>,
    /// `runner.os` for the job's runner (`Job::runner_os`): `Windows`, `macOS` or `Linux`.
    pub runner_os: &'static str,
}

impl JobContext<'_> {
    pub fn save_scope(&self) -> String {
        self.event.git_ref()
    }

    /// Where an attempt of this run keeps the artifact `name`.
    pub fn artifact_dir(&self, attempt: u32, name: &str) -> PathBuf {
        self.sim
            .artifacts_dir
            .join(self.run_id.to_string())
            .join(attempt.to_string())
            .join(name)
    }
}

pub fn run(ctx: &JobContext, workflow: &Workflow, job: &Job, needs: &Value) -> Result<JobReport> {
    std::fs::create_dir_all(&ctx.workspace)?;
    std::fs::create_dir_all(&ctx.temp)?;
    let _temp = crate::state::JobTemp::new([ctx.temp.clone()], ctx.sim.keep);
    std::fs::create_dir_all(&ctx.home)?;
    let github = ctx.event.github_context(
        &ctx.workspace.to_string_lossy(),
        ctx.run_id,
        ctx.attempt,
        ctx.sim.repository_ids,
    );
    let (defaults, _grant) = job_env::defaults(ctx, job);
    let mut state = State {
        defaults,
        env: BTreeMap::new(),
        // Commands the simulator provides come first, like tools in the runner image.
        path: if ctx.sim.bin_dir.is_dir() {
            vec![ctx.sim.bin_dir.to_string_lossy().into_owned()]
        } else {
            Vec::new()
        },
        steps: BTreeMap::new(),
        failed: false,
        cancelled: false,
        timed_out: false,
        reports: Vec::new(),
        posts: Vec::new(),
        container: job.container.clone(),
        services: job.services.clone(),
        runner_os: job.runner_os(),
    };
    for (name, value) in workflow.env.iter().chain(&job.env) {
        let scope = state.scope(ctx, &github, needs, &BTreeMap::new());
        let value = expr::interpolate(value, &scope)?;
        state.env.insert(name.clone(), value);
    }

    for step in &job.steps {
        run_step(ctx, job, step, &github, needs, &mut state)
            .with_context(|| format!("in step `{}` of job `{}`", step.display_name(), job.id))?;
    }
    for (name, post) in std::mem::take(&mut state.posts).into_iter().rev() {
        let outcome = if state.failed || state.cancelled {
            Outcome::Skipped
        } else {
            match post {
                PostStep::CacheSave { key, paths } => {
                    ctx.cache().save(&key, &paths, &ctx.save_scope())?;
                    Outcome::Success
                }
            }
        };
        state.reports.push(StepReport {
            name: format!("Post {name}"),
            id: None,
            outcome,
            conclusion: outcome,
            log: String::new(),
        });
    }

    let scope = state.scope(ctx, &github, needs, &BTreeMap::new());
    let outputs = job
        .outputs
        .iter()
        .map(|(name, value)| Ok((name.clone(), expr::interpolate(value, &scope)?)))
        .collect::<Result<_>>()?;
    let result = if state.cancelled {
        // A job with job-level `continue-on-error` that times out still reports `success` to
        // the jobs that need it, as one that fails does (seen on GitHub). A cancelled run
        // cancels it whatever it says.
        if state.timed_out && job.continue_on_error {
            Outcome::Success
        } else {
            Outcome::Cancelled
        }
    } else if state.failed && !job.continue_on_error {
        Outcome::Failure
    } else {
        Outcome::Success
    };
    Ok(JobReport {
        id: job.id.clone(),
        name: job.check_name(),
        result,
        steps: state.reports,
        outputs,
        cache_events: ctx.sim.db.cache_events(ctx.job_row)?,
    })
}

fn run_step(
    ctx: &JobContext,
    job: &Job,
    step: &Step,
    github: &Value,
    needs: &Value,
    state: &mut State,
) -> Result<()> {
    let name = step.display_name();
    let scope = state.scope(ctx, github, needs, &BTreeMap::new());
    if !expr::evaluate_condition(step.condition.as_deref(), &scope)? {
        state.record(
            step,
            name,
            Outcome::Skipped,
            Outcome::Skipped,
            String::new(),
            BTreeMap::new(),
        );
        return Ok(());
    }
    // Only a step that starts can be stopped: one its `if` skips never runs, and the run then
    // fails, saying the interruption never happened.
    if let Some((_, kind)) = ctx
        .interrupt
        .filter(|(at, _)| !state.cancelled && *at == name)
    {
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

    let (success, log, outputs) = if let Some(uses) = &step.uses {
        let with = step
            .with
            .iter()
            .map(|(k, v)| Ok((k.clone(), expr::interpolate(v, &scope)?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let result = if crate::local_action::is_local(uses) {
            let mut env = state.defaults.clone();
            env.extend(state.env.clone());
            env.extend(step_env.clone());
            crate::local_action::run(uses, &with, ctx, &env, &state.path)?
        } else {
            actions::run(uses, &with, ctx)?
        };
        state.env.extend(result.env);
        if let Some(post) = result.post {
            state.posts.push((name.clone(), post));
        }
        (result.success, result.log, result.outputs)
    } else {
        let script = expr::interpolate(step.run.as_deref().unwrap_or_default(), &scope)?;
        let mut env = state.defaults.clone();
        env.extend(state.env.clone());
        env.extend(step_env);
        // The step's own, interpolated; else the job's `defaults.run`, which holds none.
        let cwd = match (&step.working_directory, &job.working_directory) {
            (Some(dir), _) => ctx.workspace.join(expr::interpolate(dir, &scope)?),
            (None, Some(dir)) => ctx.workspace.join(dir),
            (None, None) => ctx.workspace.clone(),
        };
        let shell = step.shell.as_deref().or(job.shell.as_deref());
        if shell.is_none() && job.runner_os() == "Windows" {
            // GitHub runs it with PowerShell there, which mockci can't.
            bail!(
                "step `{name}` of job `{}` has no `shell:` on a Windows runner, where GitHub runs it with PowerShell; mockci runs only `shell: bash` (Git Bash) there",
                job.id
            );
        }
        let result = shell::run(&script, shell, &cwd, &env, &state.path, &ctx.temp)?;
        state.env.extend(result.env);
        state.path.extend(result.path);
        (result.success, result.log, result.outputs)
    };

    let outcome = if success {
        Outcome::Success
    } else {
        Outcome::Failure
    };
    let conclusion = if !success && step.continue_on_error {
        Outcome::Success
    } else {
        outcome
    };
    if conclusion == Outcome::Failure {
        state.failed = true;
    }
    state.record(step, name, outcome, conclusion, log, outputs);
    Ok(())
}
