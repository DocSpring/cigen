//! One attempt of a run: its jobs in order, each run or skipped by its `if`, a cancel or
//! time-out applied where the test asked for one, and the run's conclusion.

use crate::graph::{job_order, needs_context};
use crate::interrupt::Interruption;
use crate::job::{self, JobContext};
use crate::job_if;
use crate::report::{JobReport, Outcome, RunOrigin, RunReport};
use crate::sim::Simulator;
use crate::workflow::Workflow;
use anyhow::{Result, bail};
use std::collections::BTreeMap;

impl Simulator {
    /// Runs one attempt of a triggered run. Jobs in `kept` aren't run again: their results and
    /// outputs carry over, as for the jobs a "re-run failed jobs" leaves alone.
    pub(crate) fn run_attempt(
        &mut self,
        workflow: &Workflow,
        origin: RunOrigin,
        run_id: i64,
        attempt: u32,
        kept: &BTreeMap<String, JobReport>,
    ) -> Result<RunReport> {
        let event = &origin.event;
        if let Some(job) = workflow.jobs.values().find(|job| job.has_matrix) {
            bail!("job `{}` uses a matrix, which mockci can't run yet", job.id);
        }
        let mut reports: BTreeMap<String, JobReport> = BTreeMap::new();
        let github = event.github_context(
            "",
            run_id,
            attempt,
            self.repository_ids,
            &self.default_branch,
        );
        let interrupt = self.interrupt.take();
        if let Some(interrupt) = interrupt
            .as_ref()
            .filter(|i| i.kind == Interruption::TimeOut)
        {
            interrupt.check_timeout(workflow)?;
        }
        // The run was cancelled.
        let mut cancelled = false;
        let mut interrupted = false;
        for id in job_order(workflow)? {
            if let Some(report) = kept.get(&id) {
                reports.insert(id, report.clone());
                continue;
            }
            let resolved;
            let job = match self.resolve_runs_on(&workflow.jobs[&id], &github) {
                Some(job) => {
                    resolved = job;
                    &resolved
                }
                None => &workflow.jobs[&id],
            };
            let needs = needs_context(&job.needs, &reports);
            let job_row = self.db.start_job(run_id, attempt, &id)?;
            let report = if job_if::should_run(
                workflow,
                job,
                &needs,
                &reports,
                &github,
                // A job's `if:` sees the repository's variables, not its environment's.
                &self.vars_context(None),
                cancelled,
            )? {
                let ctx = JobContext {
                    runner_os: job.runner_os(),
                    sim: self,
                    event,
                    workflow_path: &origin.workflow,
                    run_id,
                    attempt,
                    job_row,
                    workspace: self
                        .runs_dir
                        .join(format!("{run_id}-{attempt}"))
                        .join(&id)
                        .join("workspace"),
                    temp: self
                        .runs_dir
                        .join(format!("{run_id}-{attempt}"))
                        .join(&id)
                        .join("temp"),
                    home: self.shared_home.clone().unwrap_or_else(|| {
                        self.runs_dir
                            .join(format!("{run_id}-{attempt}"))
                            .join(&id)
                            .join("home")
                    }),
                    interrupt: interrupt
                        .as_ref()
                        .filter(|interrupt| interrupt.job == id && !cancelled)
                        .map(|interrupt| (interrupt.step.as_str(), interrupt.kind)),
                };
                job::run(&ctx, workflow, job, &needs)?
            } else {
                JobReport {
                    id: id.clone(),
                    name: job.check_name(),
                    // Once the run is cancelled, a job that doesn't run is cancelled, not skipped.
                    result: if cancelled {
                        Outcome::Cancelled
                    } else {
                        Outcome::Skipped
                    },
                    steps: Vec::new(),
                    outputs: BTreeMap::new(),
                    cache_events: Vec::new(),
                    environment: None,
                    error: None,
                }
            };
            for (position, step) in report.steps.iter().enumerate() {
                self.db.record_step(
                    job_row,
                    position,
                    &step.name,
                    step.outcome.as_str(),
                    step.conclusion.as_str(),
                    &step.log,
                )?;
            }
            self.db
                .finish_job(job_row, report.check_conclusion().as_str())?;
            if let Some(interrupt) = interrupt.as_ref().filter(|i| i.job == id) {
                let stopped = report.steps.iter().any(|step| {
                    step.name == interrupt.step
                        && matches!(step.outcome, Outcome::Cancelled | Outcome::Failure)
                });
                if stopped && !interrupted {
                    interrupted = true;
                    cancelled = interrupt.kind == Interruption::Cancel;
                }
            }
            reports.insert(id, report);
        }
        if let Some(interrupt) = interrupt.filter(|_| !interrupted) {
            bail!(
                "the run was to be interrupted at step `{}` of job `{}`, which never ran",
                interrupt.step,
                interrupt.job
            );
        }
        let conclusion = conclusion(cancelled, &reports);
        self.db.finish_run(run_id, conclusion.as_str())?;
        Ok(RunReport {
            run_id,
            attempt,
            triggered: true,
            conclusion,
            jobs: reports,
            origin: Some(origin),
        })
    }
}

/// The run's conclusion: `cancelled` if it was cancelled, else `failure` if a job failed or
/// was cancelled (as a job that timed out is), else `success`.
fn conclusion(cancelled: bool, reports: &BTreeMap<String, JobReport>) -> Outcome {
    if cancelled {
        Outcome::Cancelled
    } else if reports
        .values()
        .any(|job| matches!(job.result, Outcome::Failure | Outcome::Cancelled))
    {
        Outcome::Failure
    } else {
        Outcome::Success
    }
}
