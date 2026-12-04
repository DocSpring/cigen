//! Runs one job: its steps in order with GitHub's `if:`, `continue-on-error`, outputs and
//! environment rules, then the post steps actions left behind.

use crate::actions::{self, PostStep};
use crate::event::Event;
use crate::expr::{self, Scope, Status, Value};
use crate::report::{JobReport, Outcome, StepReport};
use crate::shell;
use crate::sim::Simulator;
use crate::workflow::{Job, Step, Workflow};
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct JobContext<'a> {
    pub sim: &'a Simulator,
    pub event: &'a Event,
    pub run_id: i64,
    /// `github.run_attempt`: 1, then one more for each re-run.
    pub attempt: u32,
    pub job_row: i64,
    pub workspace: PathBuf,
    pub temp: PathBuf,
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
    reports: Vec<StepReport>,
    posts: Vec<(String, PostStep)>,
}

pub fn run(ctx: &JobContext, workflow: &Workflow, job: &Job, needs: &Value) -> Result<JobReport> {
    std::fs::create_dir_all(&ctx.workspace)?;
    std::fs::create_dir_all(&ctx.temp)?;
    let github =
        ctx.event
            .github_context(&ctx.workspace.to_string_lossy(), ctx.run_id, ctx.attempt);
    let mut state = State {
        defaults: default_env(ctx, job),
        env: BTreeMap::new(),
        // Commands the simulator provides come first, like tools in the runner image.
        path: if ctx.sim.bin_dir.is_dir() {
            vec![ctx.sim.bin_dir.to_string_lossy().into_owned()]
        } else {
            Vec::new()
        },
        steps: BTreeMap::new(),
        failed: false,
        reports: Vec::new(),
        posts: Vec::new(),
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
        let outcome = if state.failed {
            Outcome::Skipped
        } else {
            match post {
                PostStep::CacheSave { key, paths } => {
                    ctx.cache()
                        .save(&ctx.workspace, &key, &paths, &ctx.save_scope())?;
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
    let result = if state.failed && !job.continue_on_error {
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
                        ("os", Value::string("Linux")),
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
                    Value::object([(
                        "status",
                        Value::string(if self.failed { "failure" } else { "success" }),
                    )]),
                ),
            ]),
            status,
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

fn default_env(ctx: &JobContext, job: &Job) -> BTreeMap<String, String> {
    let workspace = ctx.workspace.to_string_lossy().into_owned();
    let mut env = ctx.sim.runner_env.clone();
    env.extend([
        ("CI".into(), "true".into()),
        ("GITHUB_ACTIONS".into(), "true".into()),
        ("GITHUB_EVENT_NAME".into(), ctx.event.name().into()),
        ("GITHUB_JOB".into(), job.id.clone()),
        ("GITHUB_REF".into(), ctx.event.git_ref()),
        ("GITHUB_RUN_ID".into(), ctx.run_id.to_string()),
        ("GITHUB_RUN_ATTEMPT".into(), ctx.attempt.to_string()),
        ("GITHUB_SHA".into(), ctx.event.sha().into()),
        ("GITHUB_WORKSPACE".into(), workspace),
        ("RUNNER_OS".into(), "Linux".into()),
        (
            "RUNNER_TEMP".into(),
            ctx.temp.to_string_lossy().into_owned(),
        ),
    ]);
    env
}
