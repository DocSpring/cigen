//! Runs one job: its steps in order with GitHub's `if:`, `continue-on-error`, outputs and
//! environment rules, then the post steps actions left behind.

mod background;
mod group;
mod interrupt;
mod snapshot;
mod state;
mod step;

use step::run_or_start;

use crate::actions::PostStep;
use crate::event::Event;
use crate::expr::{self, Value};
use crate::interrupt::Interruption;
use crate::job_env;
use crate::report::{JobReport, Outcome, StepReport};
use crate::sim::Simulator;
use crate::workflow::{Job, Step, Workflow};
use anyhow::{Context, Result};
use state::State;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct JobContext<'a> {
    pub sim: &'a Simulator,
    /// The job's id in the workflow, for what the simulator places on one job's runner alone
    /// (`Simulator::provide_file_in`).
    pub job_id: String,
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
    /// Whether the job's runner is a GitHub-hosted Linux or macOS one (`Job::hosted_unix`),
    /// whose workspace is three folders under its home.
    pub hosted_unix: bool,
    /// The `matrix` context: the entry's values for a job of a GitHub matrix, else empty.
    pub matrix: Value,
    /// The `strategy` context: the entry's place in its matrix, or one entry of one.
    pub strategy: Value,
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
    let mut github = ctx.event.github_context(
        &ctx.workspace.to_string_lossy(),
        ctx.run_id,
        ctx.attempt,
        ctx.sim.repository_ids,
        &ctx.sim.default_branch,
        crate::github_context::schedule_cron(
            ctx.sim.github_schedule.as_ref(),
            &workflow.on,
            ctx.event,
        )
        .as_deref(),
    );
    // The job's token works with mockci's API while the job runs (`crate::api`).
    let token = crate::api::token(ctx.run_id, ctx.attempt, ctx.job_row);
    if let Value::Object(fields) = &mut github {
        fields.insert("token".into(), Value::string(token.clone()));
        // What `GITHUB_API_URL`, `GITHUB_REPOSITORY_OWNER` and `GITHUB_WORKFLOW_REF` carry.
        fields.insert("api_url".into(), Value::string(ctx.sim.api.url.clone()));
        fields.insert("repository_owner".into(), Value::string("mockci"));
        fields.insert(
            "workflow_ref".into(),
            Value::string(job_env::workflow_ref(ctx)),
        );
    }
    let actions_read = job
        .actions_read
        .unwrap_or(ctx.sim.token_default == crate::TokenDefault::Permissive);
    let _token = crate::api::Grant::new(&ctx.sim.api, token, actions_read);
    // The event's payload, where `GITHUB_EVENT_PATH` points, as on a runner.
    let event_path = job_env::event_path(ctx);
    std::fs::create_dir_all(event_path.parent().expect("a directory"))?;
    std::fs::write(
        &event_path,
        crate::expr::to_json(&github.get("event")).to_string(),
    )?;
    let (defaults, _grant) = job_env::defaults(ctx, job);
    let mut state = State {
        defaults,
        env: BTreeMap::new(),
        // Commands the simulator provides come first, like tools in the runner image.
        path: {
            let mut path = Vec::new();
            if ctx.sim.bin_dir.is_dir() {
                path.push(ctx.sim.bin_dir.to_string_lossy().into_owned());
            }
            path.extend(crate::runner::image_tools(job.runner_os(), &ctx.temp)?);
            path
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
        runner_arch: job.runner_arch_in(ctx.sim.pool_arch),
        pending: Vec::new(),
        groups: Default::default(),
        environment: None,
    };
    // Named before anything reads `secrets`. A name that comes to `''` names no environment.
    if let Some(name) = &job.environment {
        let scope = state.scope(ctx, &github, needs, &BTreeMap::new());
        let name = expr::interpolate(name, &scope)?;
        state.environment = (!name.is_empty()).then_some(name);
    }
    // An environment whose deployment branches leave out this run's ref fails the job before any
    // step, `deployment: false` or not.
    let error = state.environment.as_ref().and_then(|name| {
        let branches = ctx.sim.environment_branches.get(name)?;
        crate::environments::refusal(name, branches, &ctx.event.git_ref())
    });
    if error.is_some() {
        state.environment = None;
        state.failed = true;
    }
    for (name, value) in workflow.env.iter().chain(&job.env) {
        let scope = state.scope(ctx, &github, needs, &BTreeMap::new());
        let value = expr::interpolate(value, &scope)?;
        state.env.insert(name.clone(), value);
    }

    for step in job.steps.iter().filter(|_| error.is_none()) {
        run_step(ctx, job, step, &github, needs, &mut state)
            .with_context(|| format!("in step `{}` of job `{}`", step.display_name(), job.id))?;
    }
    // GitHub runs an implicit `wait-all` before any post-job cleanup.
    background::wait_for_the_rest(ctx, job, &mut state)
        .with_context(|| format!("in the implicit wait-all of job `{}`", job.id))?;
    for (name, post) in std::mem::take(&mut state.posts).into_iter().rev() {
        let outcome = if state.failed || state.cancelled {
            Outcome::Skipped
        } else {
            match post {
                PostStep::CacheSave {
                    key,
                    paths,
                    cross_os,
                } => {
                    (ctx.cache().cross_os(cross_os)).save(&key, &paths, &ctx.save_scope())?;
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
            action: None,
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
        environment: state.environment.take(),
        image: None,
        error,
        entries: Vec::new(),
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
    if let Some(group) = &step.group {
        return group::run_group(ctx, job, step, group, github, needs, state);
    }
    run_or_start(ctx, job, step, github, needs, state, false)
}
