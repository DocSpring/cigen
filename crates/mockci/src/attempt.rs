//! One attempt of a run: its jobs in order, each run or skipped by its `if`, a GitHub matrix job
//! once per entry, a cancel or time-out applied where the test asked for one, and the run's
//! conclusion.

mod matrix_job;

use crate::expr::Value;
use crate::graph::{job_order, needs_context};
use crate::interrupt::{Interrupt, Interruption};
use crate::job::{self, JobContext};
use crate::job_if;
use crate::matrix::Entry;
use crate::report::{JobReport, Outcome, RunOrigin, RunReport};
use crate::sim::Simulator;
use crate::workflow::{Job, Workflow};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// What running a job of an attempt needs, and what it may change for the jobs after it.
pub(crate) struct Running<'a> {
    workflow: &'a Workflow,
    origin: &'a RunOrigin,
    run_id: i64,
    attempt: u32,
    github: &'a Value,
    /// The cancel or time-out the test asked for, if any.
    interrupt: Option<&'a Interrupt>,
    /// The run was cancelled.
    cancelled: bool,
    /// The interruption happened.
    interrupted: bool,
}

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
        let mut reports: BTreeMap<String, JobReport> = BTreeMap::new();
        if attempt > 1 {
            self.db.reopen_run(run_id)?;
        }
        let github = origin.event.github_context(
            "",
            run_id,
            attempt,
            self.repository_ids,
            &self.default_branch,
            crate::github_context::schedule_cron(
                self.github_schedule.as_ref(),
                &workflow.on,
                &origin.event,
            )
            .as_deref(),
        );
        let interrupt = self.interrupt.take();
        let mut before_job = self.before_job.take();
        if let Some(interrupt) = interrupt
            .as_ref()
            .filter(|i| i.kind == Interruption::TimeOut)
        {
            interrupt.check_timeout(workflow)?;
        }
        let mut running = Running {
            workflow,
            origin: &origin,
            run_id,
            attempt,
            github: &github,
            interrupt: interrupt.as_ref(),
            cancelled: false,
            interrupted: false,
        };
        for id in job_order(workflow)? {
            if let Some(report) = kept.get(&id) {
                reports.insert(id, report.clone());
                continue;
            }
            if let Some(before) = before_job.take_if(|before| before.job == id) {
                before.apply(&self.db, run_id, self.now)?;
            }
            let job = &workflow.jobs[&id];
            let needs = needs_context(&job.needs, &reports);
            // GitHub decides a job's `if` before it reads its `strategy`: a matrix job that
            // doesn't run never has its matrix evaluated.
            let runs = job_if::should_run(
                workflow,
                job,
                &needs,
                &reports,
                &github,
                // A job's `if:` sees the repository's variables, not its environment's.
                &self.vars_context(None),
                running.cancelled,
            )?;
            let report = match (&job.strategy, runs) {
                (_, false) => self.not_run(&running, job, &job.check_name())?,
                (Some(strategy), true) => self.run_matrix(&mut running, job, strategy, &needs)?,
                (None, true) => {
                    let strategy = crate::matrix::strategy_context(0, 1, true, 1);
                    self.run_job(&mut running, job, &needs, None, strategy)?
                }
            };
            reports.insert(id, report);
        }
        if let Some(before) = before_job {
            bail!(
                "the cache or artifacts were to change before job `{}`, which isn't in the workflow",
                before.job
            );
        }
        if let Some(interrupt) = interrupt.as_ref().filter(|_| !running.interrupted) {
            bail!(
                "the run was to be interrupted at step `{}` of job `{}`, which never ran",
                interrupt.step,
                interrupt.job
            );
        }
        let conclusion = conclusion(running.cancelled, &reports);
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

    /// Runs `job`, or one entry of its matrix (`entry`, with its position), as a job of its own,
    /// with the `strategy` context it sees.
    fn run_job(
        &self,
        running: &mut Running,
        job: &Job,
        needs: &Value,
        entry: Option<(usize, &Entry)>,
        strategy: Value,
    ) -> Result<JobReport> {
        let matrix = entry.map_or_else(|| Value::object::<&str>([]), |(_, entry)| entry.context());
        let resolved;
        let job = match self.resolve_runs_on(job, running.github, &matrix) {
            Some(job) => {
                resolved = job;
                &resolved
            }
            None => job,
        };
        let name = match entry {
            Some((_, entry)) => entry.job_name(&job.check_name()),
            None => job.check_name(),
        };
        // Each entry has a runner of its own.
        let mut dir = self
            .runs_dir
            .join(format!("{}-{}", running.run_id, running.attempt))
            .join(&job.id);
        if let Some((index, _)) = entry {
            dir = dir.join(format!("entry-{index}"));
        }
        let job_row = self.db.start_job(running.run_id, running.attempt, &name)?;
        let home = self.shared_home.clone().unwrap_or_else(|| dir.join("home"));
        let ctx = JobContext {
            job_id: job.id.clone(),
            runner_os: job.runner_os(),
            hosted_unix: job.hosted_unix(),
            sim: self,
            event: &running.origin.event,
            workflow_path: &running.origin.workflow,
            run_id: running.run_id,
            attempt: running.attempt,
            job_row,
            workspace: workspace(job, &dir),
            temp: dir.join("temp"),
            home,
            // The interruption happens once, in the first entry that reaches its step.
            interrupt: running
                .interrupt
                .filter(|interrupt| {
                    interrupt.job == job.id && !running.cancelled && !running.interrupted
                })
                .map(|interrupt| (interrupt.step.as_str(), interrupt.kind)),
            matrix,
            strategy,
        };
        let mut report = job::run(&ctx, running.workflow, job, needs)?;
        report.name = name;
        self.finish(job_row, &report)?;
        if let Some(interrupt) = running.interrupt.filter(|i| i.job == job.id) {
            let stopped = report.steps.iter().any(|step| {
                step.name == interrupt.step
                    && matches!(step.outcome, Outcome::Cancelled | Outcome::Failure)
            });
            if stopped && !running.interrupted {
                running.interrupted = true;
                running.cancelled = interrupt.kind == Interruption::Cancel;
            }
        }
        Ok(report)
    }

    /// A job (or a matrix entry, `name`) that doesn't run: skipped by its `if`, or, once the run
    /// is cancelled, cancelled.
    fn not_run(&self, running: &Running, job: &Job, name: &str) -> Result<JobReport> {
        let result = if running.cancelled {
            Outcome::Cancelled
        } else {
            Outcome::Skipped
        };
        self.never_started(running, job, name, result)
    }

    /// A job (or matrix entry) that never started, with the result GitHub gives it.
    fn never_started(
        &self,
        running: &Running,
        job: &Job,
        name: &str,
        result: Outcome,
    ) -> Result<JobReport> {
        let report = JobReport {
            id: job.id.clone(),
            name: name.to_string(),
            result,
            steps: Vec::new(),
            outputs: BTreeMap::new(),
            cache_events: Vec::new(),
            environment: None,
            image: None,
            error: None,
            entries: Vec::new(),
        };
        let job_row = self.db.start_job(running.run_id, running.attempt, name)?;
        self.finish(job_row, &report)?;
        Ok(report)
    }

    /// Writes a job's steps and conclusion to its row.
    fn finish(&self, job_row: i64, report: &JobReport) -> Result<()> {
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
            .finish_job(job_row, report.check_conclusion().as_str())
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

/// A job's workspace. On Windows it's `D/a/repo/repo` under the job's directory, as on
/// GitHub's hosted image (`D:\\a\\<repo>\\<repo>`, with the home on `C:`), so a `~/` path a
/// hosted Linux job saved lands three folders up, in `D/`, and not in the job's home
/// (`Cache::restore`). Elsewhere it's beside the home.
fn workspace(job: &crate::workflow::Job, dir: &std::path::Path) -> std::path::PathBuf {
    if job.runner_os() == "Windows" {
        dir.join("D").join("a").join("repo").join("repo")
    } else {
        dir.join("workspace")
    }
}
