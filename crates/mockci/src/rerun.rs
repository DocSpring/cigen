//! Re-running a GitHub Actions run, as the run page's buttons do. A re-run is the next attempt
//! of the same run: the same event, commit and ref, `github.run_attempt` one higher, and the
//! run's artifacts still there.
//!
//! - "Re-run all jobs" runs every job again.
//! - "Re-run failed jobs" runs the failed jobs and every job that depends on them. The other
//!   jobs keep their results and outputs from the previous attempt, and the jobs that run again
//!   can use them.

use crate::graph::with_dependents;
use crate::report::{JobReport, Outcome, RunReport};
use crate::sim::Simulator;
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, BTreeSet};

impl Simulator {
    /// "Re-run all jobs": the next attempt of `previous`'s run, with every job run again.
    pub fn rerun_all(&mut self, previous: &RunReport) -> Result<RunReport> {
        self.rerun(previous, &BTreeMap::new())
    }

    /// "Re-run failed jobs": the next attempt of `previous`'s run, running its failed jobs and
    /// the jobs that depend on them, and keeping the rest.
    pub fn rerun_failed(&mut self, previous: &RunReport) -> Result<RunReport> {
        // GitHub's docs don't say whether "re-run failed jobs" re-runs cancelled ones, so mockci
        // doesn't guess.
        if let Some(job) = previous
            .jobs
            .values()
            .find(|job| job.result == Outcome::Cancelled)
        {
            bail!(
                "job `{}` of run {} was cancelled, and mockci doesn't model \"re-run failed jobs\" over cancelled jobs",
                job.id,
                previous.run_id
            );
        }
        // GitHub re-runs only a matrix job's failed entries, which mockci doesn't model.
        if let Some(job) = previous.jobs.values().find(|job| {
            job.result == Outcome::Failure
                && (!job.entries.is_empty()
                    || job
                        .error
                        .as_deref()
                        .is_some_and(|error| error.starts_with("strategy could not be evaluated")))
        }) {
            bail!(
                "job `{}` of run {} is a matrix job that failed, and mockci doesn't model \"re-run failed jobs\" over a matrix",
                job.id,
                previous.run_id
            );
        }
        let failed: BTreeSet<String> = previous
            .jobs
            .values()
            .filter(|job| job.result == Outcome::Failure)
            .map(|job| job.id.clone())
            .collect();
        if failed.is_empty() {
            bail!(
                "run {} has no failed jobs, so GitHub offers no \"re-run failed jobs\"",
                previous.run_id
            );
        }
        let origin = origin_of(previous)?;
        let workflow = self.workflow_at(&origin.workflow, &origin.event)?;
        let rerun = with_dependents(&workflow, &failed);
        let kept: BTreeMap<String, JobReport> = previous
            .jobs
            .iter()
            .filter(|(id, _)| !rerun.contains(*id))
            .map(|(id, job)| (id.clone(), job.clone()))
            .collect();
        self.rerun(previous, &kept)
    }

    fn rerun(
        &mut self,
        previous: &RunReport,
        kept: &BTreeMap<String, JobReport>,
    ) -> Result<RunReport> {
        let origin = origin_of(previous)?.clone();
        if !previous.triggered {
            bail!(
                "run {} never started (its `on:` didn't match), so it can't be re-run",
                previous.run_id
            );
        }
        let workflow = self.workflow_at(&origin.workflow, &origin.event)?;
        self.run_attempt(
            &workflow,
            origin,
            previous.run_id,
            previous.attempt + 1,
            kept,
        )
    }
}

fn origin_of(run: &RunReport) -> Result<&crate::report::RunOrigin> {
    run.origin
        .as_ref()
        .context("only GitHub Actions runs can be re-run in mockci")
}
