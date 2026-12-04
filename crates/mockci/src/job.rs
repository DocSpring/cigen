//! Runs one job: its steps in order with GitHub's `if:`, `continue-on-error`, outputs and
//! environment rules, then the post steps actions left behind.

use crate::actions::{self, PostStep};
use crate::event::Event;
use crate::expr::{self, Scope, Status, Value};
use crate::job_env;
use crate::report::{JobReport, Outcome, StepReport};
use crate::services::{self, Service};
use crate::shell;
use crate::sim::Simulator;
use crate::workflow::{Job, Step, Workflow};
use anyhow::{Context, Result, bail};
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
    /// The step (by name) during which the run is cancelled, if it's in this job.
    pub cancel_at: Option<&'a str>,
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

struct State {
    /// Variables every runner sets in the process environment. Not in the `env` context.
    defaults: BTreeMap<String, String>,
    /// The `env` context: workflow and job `env`, plus what steps wrote to `GITHUB_ENV`.
    env: BTreeMap<String, String>,
    path: Vec<String>,
    steps: BTreeMap<String, Value>,
    failed: bool,
    /// The run was cancelled while this job ran.
    cancelled: bool,
    reports: Vec<StepReport>,
    posts: Vec<(String, PostStep)>,
    container: Option<String>,
    services: BTreeMap<String, Service>,
    /// `runner.os`, from the job's runner label.
    runner_os: &'static str,
}

pub fn run(ctx: &JobContext, workflow: &Workflow, job: &Job, needs: &Value) -> Result<JobReport> {
    std::fs::create_dir_all(&ctx.workspace)?;
    std::fs::create_dir_all(&ctx.temp)?;
    let _temp = crate::state::JobTemp::new([ctx.temp.clone()], ctx.sim.keep);
    std::fs::create_dir_all(&ctx.home)?;
    let github =
        ctx.event
            .github_context(&ctx.workspace.to_string_lossy(), ctx.run_id, ctx.attempt);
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
        Outcome::Cancelled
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
    // The cancel arrives while this step runs: it stops, and the rest are evaluated again with
    // `cancelled()` true (observed on GitHub; see MOCK_CI.md).
    if !state.cancelled && ctx.cancel_at == Some(name.as_str()) {
        state.cancelled = true;
        state.record(
            step,
            name,
            Outcome::Cancelled,
            Outcome::Cancelled,
            "the run was cancelled during this step".into(),
            BTreeMap::new(),
        );
        return Ok(());
    }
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
        let result = actions::run(uses, &with, ctx)?;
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
        let cwd = match &step.working_directory {
            Some(dir) => ctx.workspace.join(expr::interpolate(dir, &scope)?),
            None => ctx.workspace.clone(),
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

impl State {
    fn scope(
        &self,
        ctx: &JobContext,
        github: &Value,
        needs: &Value,
        step_env: &BTreeMap<String, String>,
    ) -> Scope {
        let env = self
            .env
            .iter()
            .chain(step_env)
            .map(|(k, v)| (k.clone(), Value::string(v.clone())));
        let status = if self.failed {
            Status::Failure
        } else if self.cancelled {
            Status::Incomplete
        } else {
            Status::Success
        };
        Scope {
            contexts: Value::object([
                ("github", github.clone()),
                ("env", Value::object(env)),
                ("steps", Value::Object(self.steps.clone())),
                ("needs", needs.clone()),
                (
                    "runner",
                    Value::object([
                        ("os", Value::string(self.runner_os)),
                        ("arch", Value::string("X64")),
                    ]),
                ),
                (
                    "secrets",
                    Value::object(
                        ctx.sim
                            .secrets
                            .iter()
                            .map(|(k, v)| (k.clone(), Value::string(v.clone()))),
                    ),
                ),
                ("vars", Value::object::<&str>([])),
                ("matrix", Value::object::<&str>([])),
                ("inputs", Value::object::<&str>([])),
                (
                    "job",
                    services::job_context(
                        if self.failed {
                            "failure"
                        } else if self.cancelled {
                            "cancelled"
                        } else {
                            "success"
                        },
                        self.container.as_deref(),
                        &self.services,
                    ),
                ),
            ]),
            status,
            cancelled: self.cancelled,
            workspace: Some(ctx.workspace.clone()),
        }
    }

    fn record(
        &mut self,
        step: &Step,
        name: String,
        outcome: Outcome,
        conclusion: Outcome,
        log: String,
        outputs: BTreeMap<String, String>,
    ) {
        if let Some(id) = &step.id {
            let outputs = outputs
                .iter()
                .map(|(k, v)| (k.clone(), Value::string(v.clone())));
            self.steps.insert(
                id.clone(),
                Value::object([
                    ("outputs", Value::object(outputs)),
                    ("outcome", Value::string(outcome.as_str())),
                    ("conclusion", Value::string(conclusion.as_str())),
                ]),
            );
        }
        self.reports.push(StepReport {
            name,
            id: step.id.clone(),
            outcome,
            conclusion,
            log,
        });
    }
}
