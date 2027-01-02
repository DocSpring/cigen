//! A CircleCI pipeline: the config at the event's commit, its setup workflow and the config it
//! continues with, or its own workflows; each workflow's jobs in `requires` order.

use super::config::WorkflowJob;
use super::config::{self, Config, Workflow};
use super::continuation::{carried_over, set_by_trigger};
use super::env::{branch, pipeline_values};
use super::job::{ContinuationSlot, Continued, JobRun};
use super::order::order;
use super::params::{self, Values};
use super::paths::JobDirs;
use super::report::PipelineReport;
use super::trigger;
use super::workspace;
use crate::event::Event;
use crate::report::{JobReport, Outcome, RunReport};
use crate::sim::Simulator;
use anyhow::{Context, Result, bail};
use serde_yaml::Value as Yaml;
use std::collections::{BTreeMap, BTreeSet};

pub const CONFIG_PATH: &str = ".circleci/config.yml";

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
        trigger::check_event(event)?;
        let text = crate::git::run(
            &["show", &format!("{}:{CONFIG_PATH}", event.sha())],
            &self.repo,
        )
        .with_context(|| format!("reading {CONFIG_PATH} at {}", event.sha()))?;
        let config = config::parse(&text).with_context(|| format!("in {CONFIG_PATH}"))?;
        let id = super::env::pipeline_id();
        let (values, resolved) =
            pipeline_values(&config, &parameters, event, self.circleci_trigger(), &id)?;
        trigger::check_known(&text, &values).with_context(|| format!("in {CONFIG_PATH}"))?;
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
        let mut slot = ContinuationSlot {
            set_by_trigger: set_by_trigger(&config, &parameters)?,
            continued: None,
        };
        let setup = self.run_workflows(&config, &values, event, Some(&mut slot))?;
        report.setup = setup.into_values().next();
        report.parameters = BTreeMap::new();
        match slot.continued {
            None => {}
            Some(Continued { config: None, .. }) => report.finished = true,
            Some(Continued {
                config: Some(text),
                parameters: continued_parameters,
            }) => {
                let config = config::parse(&text).context("in the continued config")?;
                let parameters = carried_over(&config, &parameters, continued_parameters);
                let (values, resolved) =
                    pipeline_values(&config, &parameters, event, self.circleci_trigger(), &id)?;
                trigger::check_known(&text, &values).context("in the continued config")?;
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
        mut continuation: Option<&mut ContinuationSlot>,
    ) -> Result<BTreeMap<String, RunReport>> {
        let mut runs = BTreeMap::new();
        for (name, workflow) in &config.workflows {
            let when = match &workflow.when {
                None => true,
                Some(when) => super::logic::evaluate(&params::substitute_yaml(when, values)?)
                    .with_context(|| format!("workflow `{name}`'s `when`"))?,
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
        mut continuation: Option<&mut ContinuationSlot>,
    ) -> Result<RunReport> {
        let branch = branch(event);
        let run_id =
            self.db
                .start_run(name, event.name(), &event.git_ref(), event.sha(), self.now)?;
        let mut reports: BTreeMap<String, JobReport> = BTreeMap::new();
        let ordered = order(workflow, &branch, &super::env::tag(event))?;
        let layers = self.runs_dir.join(run_id.to_string()).join("workspace");
        // A held approval and the jobs behind it, which wait as long as it does.
        let mut waiting: BTreeSet<&str> = BTreeSet::new();
        for &entry in &ordered {
            let job_row = self.db.start_job(run_id, 1, &entry.name)?;
            let held = entry.approval && self.circleci_held.contains(&entry.name);
            let behind = entry
                .requires
                .iter()
                .find(|need| waiting.contains(need.job.as_str()));
            if held || behind.is_some() {
                waiting.insert(entry.name.as_str());
                let log = match behind {
                    Some(need) => format!("waiting for `{}`, which is on hold", need.job),
                    None => "on hold: the test holds this approval".to_string(),
                };
                let report = unrun(entry, &log);
                self.db.finish_job(job_row, report.result.as_str())?;
                reports.insert(entry.name.clone(), report);
                continue;
            }
            // A required job the branch filters left out has no report and is ignored.
            let blocked = entry.requires.iter().any(|need| {
                reports
                    .get(&need.job)
                    .is_some_and(|report| !need.statuses.iter().any(|s| s == status(report)))
            });
            let report = if blocked {
                unrun(entry, "")
            } else if entry.approval {
                approved(entry)
            } else {
                let job = &config.jobs[&entry.job];
                let steps = params::substitute_yaml(&Yaml::Sequence(job.steps.clone()), values)?;
                let Yaml::Sequence(steps) = steps else {
                    unreachable!()
                };
                let steps = params::expand(config, &steps, values)
                    .with_context(|| format!("in job `{}`", entry.job))?;
                let job_dir = self.runs_dir.join(run_id.to_string()).join(&entry.name);
                let total = job.parallelism;
                let mut containers = Vec::new();
                for index in 0..total {
                    let dir = if total == 1 {
                        job_dir.clone()
                    } else {
                        job_dir.join(format!("node-{index}"))
                    };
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
                    env.insert("CIRCLE_NODE_INDEX".into(), index.to_string());
                    env.insert("CIRCLE_NODE_TOTAL".into(), total.to_string());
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
                    // A context's variables, then the job's `environment`, which CircleCI lets
                    // override them.
                    for name in &entry.contexts {
                        let Some(vars) = self.circleci_contexts.get(name) else {
                            bail!(
                                "job `{}` asks for context `{name}`, which mockci doesn't have: add it with `Simulator::circleci_context`",
                                entry.name
                            );
                        };
                        env.extend(vars.iter().map(|(k, v)| (k.clone(), v.clone())));
                    }
                    let template_env = env.clone();
                    for (key, value) in &job.environment {
                        env.insert(key.clone(), params::substitute_env(value, values)?);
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
                    containers.push(run.run(&entry.name, &steps)?);
                }
                let mut report = super::containers::merge(containers);
                report.image = Some(params::substitute_env(&job.image, values)?);
                report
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
        held_jobs_stayed_unrun(&ordered, &reports, &waiting)?;
        let conclusion = if reports.values().any(|job| job.result == Outcome::Failure) {
            Outcome::Failure
        } else {
            Outcome::Success
        };
        self.db.finish_run(run_id, conclusion.as_str())?;
        Ok(RunReport {
            run_id,
            attempt: 1,
            triggered: true,
            conclusion,
            jobs: reports,
            origin: None,
        })
    }
}

/// A self-check: no job behind a held approval ran. A job that did would have run unapproved,
/// so the run fails rather than report it.
fn held_jobs_stayed_unrun(
    ordered: &[&WorkflowJob],
    reports: &BTreeMap<String, JobReport>,
    waiting: &BTreeSet<&str>,
) -> Result<()> {
    for entry in ordered {
        let ran = reports
            .get(&entry.name)
            .is_some_and(|report| report.result != Outcome::Skipped);
        if let Some(need) = (entry.requires.iter()).find(|need| waiting.contains(need.job.as_str()))
            && ran
        {
            bail!(
                "`{}` ran, but `{}` is on hold: a job behind a held approval must wait",
                entry.name,
                need.job
            );
        }
    }
    Ok(())
}

/// A job that doesn't run: blocked by a failed need, or waiting on a held approval (`log`).
fn unrun(entry: &WorkflowJob, log: &str) -> JobReport {
    JobReport {
        id: entry.name.clone(),
        name: entry.name.clone(),
        result: Outcome::Skipped,
        steps: if log.is_empty() {
            Vec::new()
        } else {
            vec![note("Waiting", log, Outcome::Skipped)]
        },
        outputs: BTreeMap::new(),
        cache_events: Vec::new(),
        environment: None,
        image: None,
        error: None,
        entries: Vec::new(),
    }
}

/// An approval the test doesn't hold: approved as the workflow reaches it.
fn approved(entry: &WorkflowJob) -> JobReport {
    JobReport {
        result: Outcome::Success,
        steps: vec![note(
            "Approval",
            "approved: mockci approves every approval a test doesn't hold",
            Outcome::Success,
        )],
        ..unrun(entry, "")
    }
}

fn note(name: &str, log: &str, outcome: Outcome) -> crate::report::StepReport {
    crate::report::StepReport {
        name: name.to_string(),
        id: None,
        outcome,
        conclusion: outcome,
        log: log.to_string(),
        action: None,
    }
}

/// A finished job's status, as `requires` names it. A blocked job ends as `not_run`.
fn status(report: &JobReport) -> &'static str {
    match report.result {
        Outcome::Success => "success",
        Outcome::Failure => "failed",
        Outcome::Skipped => "not_run",
        Outcome::Cancelled => "canceled",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, requires: &[&str]) -> WorkflowJob {
        WorkflowJob {
            job: name.into(),
            name: name.into(),
            requires: (requires.iter())
                .map(|job| super::super::config::Requirement {
                    job: job.to_string(),
                    statuses: vec!["success".into()],
                })
                .collect(),
            branches_only: Vec::new(),
            branches_ignore: Vec::new(),
            tags: None,
            approval: false,
            contexts: Vec::new(),
        }
    }

    /// A job behind a held approval that ran anyway fails the run (the self-check's own test:
    /// the workflow runner never lets one run).
    #[test]
    fn a_job_that_ran_behind_a_held_approval_fails_the_run() {
        let (hold, deploy) = (entry("hold", &[]), entry("deploy", &["hold"]));
        let ordered = [&hold, &deploy];
        let waiting: BTreeSet<&str> = ["hold"].into();
        let mut reports = BTreeMap::new();
        reports.insert("hold".to_string(), unrun(&hold, "on hold"));
        reports.insert("deploy".to_string(), unrun(&deploy, ""));
        held_jobs_stayed_unrun(&ordered, &reports, &waiting).unwrap();
        reports.get_mut("deploy").unwrap().result = Outcome::Success;
        let error = held_jobs_stayed_unrun(&ordered, &reports, &waiting).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("`deploy` ran, but `hold` is on hold"),
            "{error}"
        );
    }
}
