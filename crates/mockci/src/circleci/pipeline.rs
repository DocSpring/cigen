//! A CircleCI pipeline: the config at the event's commit, its setup workflow and the config it
//! continues with, or its own workflows; each workflow's jobs in `requires` order.

use super::config::{self, Config, Workflow};
use super::continuation::json_to_yaml;
use super::job::{Continued, JobRun};
use super::order::order;
use super::params::{self, Values};
use super::paths::JobDirs;
use super::report::PipelineReport;
use super::workspace;
use crate::event::Event;
use crate::report::{JobReport, Outcome, RunReport};
use crate::sim::Simulator;
use anyhow::{Context, Result, bail};
use serde_yaml::Value as Yaml;
use std::collections::BTreeMap;

pub const CONFIG_PATH: &str = ".circleci/config.yml";

/// The branch CircleCI builds: a pull request builds its head branch's commit, so pass the
/// head commit as the event's `sha`.
fn branch(event: &Event) -> String {
    match event {
        Event::Push { branch, .. } => branch.clone(),
        Event::PullRequest { head, .. } => head.clone(),
    }
}

impl Simulator {
    /// Runs `.circleci/config.yml` as it is at the event's commit, as CircleCI would.
    pub fn run_circleci(&mut self, event: &Event) -> Result<PipelineReport> {
        self.run_circleci_with(event, serde_json::Map::new())
    }

    /// `run_circleci`, triggered with these pipeline parameters.
    pub fn run_circleci_with(
        &mut self,
        event: &Event,
        parameters: serde_json::Map<String, serde_json::Value>,
    ) -> Result<PipelineReport> {
        let text = crate::git::run(
            &["show", &format!("{}:{CONFIG_PATH}", event.sha())],
            &self.repo,
        )
        .with_context(|| format!("reading {CONFIG_PATH} at {}", event.sha()))?;
        let config = config::parse(&text).with_context(|| format!("in {CONFIG_PATH}"))?;
        let (values, resolved) = pipeline_values(&config, &parameters, event)?;
        let mut report = PipelineReport {
            setup: None,
            workflows: BTreeMap::new(),
            parameters: resolved,
            finished: false,
        };
        if !config.setup {
            report.workflows = self.run_workflows(&config, &values, event, None)?;
            return Ok(report);
        }
        let mut continued = None;
        let setup = self.run_workflows(&config, &values, event, Some(&mut continued))?;
        report.setup = setup.into_values().next();
        report.parameters = BTreeMap::new();
        match continued {
            None => {}
            Some(Continued { config: None, .. }) => report.finished = true,
            Some(Continued {
                config: Some(text),
                parameters,
            }) => {
                let config = config::parse(&text).context("in the continued config")?;
                let (values, resolved) = pipeline_values(&config, &parameters, event)?;
                report.parameters = resolved;
                report.workflows = self.run_workflows(&config, &values, event, None)?;
            }
        }
        Ok(report)
    }

    fn run_workflows(
        &mut self,
        config: &Config,
        values: &Values,
        event: &Event,
        mut continuation: Option<&mut Option<Continued>>,
    ) -> Result<BTreeMap<String, RunReport>> {
        let mut runs = BTreeMap::new();
        for (name, workflow) in &config.workflows {
            let when = match &workflow.when {
                None => true,
                Some(when) => match params::substitute_yaml(when, values)? {
                    Yaml::Bool(b) => b,
                    Yaml::String(s) if s == "true" || s == "false" => s == "true",
                    other => bail!(
                        "workflow `{name}`: mockci models only a boolean `when`, found {other:?}"
                    ),
                },
            };
            if when {
                let run = self
                    .run_workflow(
                        config,
                        name,
                        workflow,
                        values,
                        event,
                        continuation.as_deref_mut(),
                    )
                    .with_context(|| format!("in workflow `{name}`"))?;
                runs.insert(name.clone(), run);
            }
        }
        Ok(runs)
    }

    fn run_workflow(
        &mut self,
        config: &Config,
        name: &str,
        workflow: &Workflow,
        values: &Values,
        event: &Event,
        mut continuation: Option<&mut Option<Continued>>,
    ) -> Result<RunReport> {
        let branch = branch(event);
        let run_id =
            self.db
                .start_run(name, event.name(), &event.git_ref(), event.sha(), self.now)?;
        let mut reports: BTreeMap<String, JobReport> = BTreeMap::new();
        let ordered = order(workflow, &branch)?;
        let layers = self.runs_dir.join(run_id.to_string()).join("workspace");
        for &entry in &ordered {
            let job_row = self.db.start_job(run_id, &entry.name)?;
            // A required job the branch filters left out has no report and is ignored.
            let blocked = entry.requires.iter().any(|need| {
                reports
                    .get(&need.job)
                    .is_some_and(|report| !need.statuses.iter().any(|s| s == status(report)))
            });
            let report = if blocked {
                JobReport {
                    id: entry.name.clone(),
                    result: Outcome::Skipped,
                    steps: Vec::new(),
                    outputs: BTreeMap::new(),
                    cache_events: Vec::new(),
                }
            } else {
                let job = &config.jobs[&entry.job];
                let steps = params::substitute_yaml(&Yaml::Sequence(job.steps.clone()), values)?;
                let Yaml::Sequence(steps) = steps else {
                    unreachable!()
                };
                let steps = params::expand(config, &steps, values)
                    .with_context(|| format!("in job `{}`", entry.job))?;
                let dir = self.runs_dir.join(run_id.to_string()).join(&entry.name);
                let home = dir.join("home");
                let working = job.working_directory.as_deref().unwrap_or("~/project");
                if !working.starts_with('~') {
                    bail!(
                        "job `{}`: mockci runs steps on the host, so `working_directory` must start with `~`, got `{working}`",
                        entry.job
                    );
                }
                let tmp = dir.join("tmp");
                let dirs = JobDirs {
                    home: &home,
                    tmp: &tmp,
                    working_directory: &home,
                };
                let working = dirs.resolve(working, "the job's working_directory")?;
                let mut env = self.circleci_env(event, &branch, &entry.name, run_id, job_row);
                env.insert(
                    "CIRCLE_WORKING_DIRECTORY".into(),
                    working.to_string_lossy().into_owned(),
                );
                if continuation.is_some() {
                    env.insert(
                        "CIRCLE_CONTINUATION_KEY".into(),
                        format!("mockci-continuation-{run_id}"),
                    );
                }
                let template_env = env.clone();
                for (key, value) in &job.environment {
                    env.insert(key.clone(), params::substitute(value, values)?);
                }
                let mut run = JobRun {
                    sim: self,
                    event,
                    job_row,
                    branch: branch.clone(),
                    home,
                    working_directory: working,
                    temp: dir.join("temp"),
                    tmp,
                    bin: dir.join("bin"),
                    workspace: layers.join(&entry.name),
                    upstream: workspace::upstream_layers(&ordered, entry, &layers),
                    env,
                    template_env,
                    continuation: continuation.as_deref_mut(),
                    started: std::time::SystemTime::now(),
                };
                run.run(&entry.name, &steps)?
            };
            for (position, step) in report.steps.iter().enumerate() {
                let (outcome, conclusion) = (step.outcome.as_str(), step.conclusion.as_str());
                self.db.record_step(
                    job_row, position, &step.name, outcome, conclusion, &step.log,
                )?;
            }
            self.db.finish_job(job_row, report.result.as_str())?;
            reports.insert(entry.name.clone(), report);
        }
        let conclusion = if reports.values().any(|job| job.result == Outcome::Failure) {
            Outcome::Failure
        } else {
            Outcome::Success
        };
        self.db.finish_run(run_id, conclusion.as_str())?;
        Ok(RunReport {
            run_id,
            triggered: true,
            conclusion,
            jobs: reports,
        })
    }

    /// The variables CircleCI sets in every job, then the project's environment variables
    /// (the simulator's secrets and runner environment).
    fn circleci_env(
        &self,
        event: &Event,
        branch: &str,
        job: &str,
        run_id: i64,
        job_row: i64,
    ) -> BTreeMap<String, String> {
        let repo_name = self
            .repo
            .file_name()
            .map_or("repo".into(), |n| n.to_string_lossy().into_owned());
        let mut env = BTreeMap::from([
            ("CI".to_string(), "true".to_string()),
            ("CIRCLECI".into(), "true".into()),
            ("CIRCLE_BRANCH".into(), branch.to_string()),
            ("CIRCLE_SHA1".into(), event.sha().to_string()),
            ("CIRCLE_JOB".into(), job.to_string()),
            ("CIRCLE_BUILD_NUM".into(), job_row.to_string()),
            (
                "CIRCLE_WORKFLOW_ID".into(),
                format!("mockci-workflow-{run_id}"),
            ),
            (
                "CIRCLE_REPOSITORY_URL".into(),
                format!("file://{}", self.repo.display()),
            ),
            ("CIRCLE_PROJECT_USERNAME".into(), "mockci".into()),
            ("CIRCLE_PROJECT_REPONAME".into(), repo_name.clone()),
        ]);
        if let Event::PullRequest { number, .. } = event {
            env.insert("CIRCLE_PR_NUMBER".into(), number.to_string());
            env.insert(
                "CIRCLE_PULL_REQUEST".into(),
                format!("https://github.com/mockci/{repo_name}/pull/{number}"),
            );
        }
        env.extend(self.secrets.clone());
        env.extend(self.runner_env.clone());
        env
    }
}

/// `<< pipeline.* >>` values for a config, from the parameters it was given.
fn pipeline_values(
    config: &Config,
    given: &serde_json::Map<String, serde_json::Value>,
    event: &Event,
) -> Result<(Values, BTreeMap<String, String>)> {
    let resolved = params::resolve(&config.parameters, &json_to_yaml(given)?, "the pipeline")?;
    let mut values = Values::from([
        ("pipeline.git.branch".to_string(), branch(event)),
        ("pipeline.git.revision".to_string(), event.sha().to_string()),
    ]);
    for (name, value) in &resolved {
        values.insert(format!("pipeline.parameters.{name}"), value.clone());
    }
    Ok((values, resolved))
}

/// A finished job's status, as `requires` names it. A blocked job ends as `not_run`.
fn status(report: &JobReport) -> &'static str {
    match report.result {
        Outcome::Success => "success",
        Outcome::Failure => "failed",
        Outcome::Skipped => "not_run",
    }
}
