//! A run interrupted while a step runs: cancelled, or timed out. Each modelled on what GitHub did
//! with the same workflows (MOCK_CI.md cites the runs).

use crate::workflow::Workflow;
use anyhow::{Context, Result, bail};

/// What stops the step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Interruption {
    /// The run is cancelled: the job ends `cancelled`, and so does every job that hadn't started
    /// unless its `if` has `always()` or `cancelled()`. The run concludes `cancelled`.
    Cancel,
    /// A `timeout-minutes` runs out. On the step, the step fails (`continue-on-error` applies).
    /// On the job, the job ends `cancelled` with `cancelled()` true in its later steps, but the
    /// run isn't cancelled: the jobs after it see a `cancelled` need, and the run concludes
    /// `failure`.
    TimeOut,
}

/// Where the next run is interrupted.
#[derive(Debug, Clone)]
pub(crate) struct Interrupt {
    pub job: String,
    /// The step's name, as GitHub shows it before expressions in it are evaluated.
    pub step: String,
    pub kind: Interruption,
}

impl Interrupt {
    /// A time-out needs a `timeout-minutes` to run out: on the step, or on its job.
    pub(crate) fn check_timeout(&self, workflow: &Workflow) -> Result<()> {
        let job = workflow
            .jobs
            .get(&self.job)
            .with_context(|| format!("the workflow has no job `{}` to time out", self.job))?;
        let step_has_one = job
            .steps
            .iter()
            .any(|step| step.display_name() == self.step && step.timeout_minutes.is_some());
        if !step_has_one && job.timeout_minutes.is_none() {
            bail!(
                "step `{}` of job `{}` can't time out: neither it nor its job sets `timeout-minutes`",
                self.step,
                self.job
            );
        }
        Ok(())
    }
}
