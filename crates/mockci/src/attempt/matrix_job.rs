//! A job that runs GitHub's own matrix: one job per entry, then the job as its dependents see it.
//!
//! - A matrix that can't be evaluated, or has no entries, gets the job no entries: GitHub shows
//!   no job for it, and its dependents see `failure`
//!   (https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47848620773,
//!   https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47849113038). The error is
//!   mockci's own wording; GitHub's isn't in its API.
//! - Under `fail-fast` (the default), an entry that fails cancels the entries still running
//!   (https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47849113096). mockci runs
//!   entries one at a time in order, so the entries before the failing one finish, and those
//!   after it are cancelled without starting.
//! - The job's result is `failure` when any entry failed (cancelled ones included, in the run
//!   above), `cancelled` when the run was cancelled, otherwise `success`. An entry under
//!   `continue-on-error: true` that fails succeeds, as a single job does, so it cancels nothing
//!   and leaves the job successful, as GitHub did
//!   (https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47868417683).
//! - Its outputs are every entry's, merged: on GitHub the value of an output two entries set
//!   depends on which finished last (in the run above, a cancelled entry's value won over an
//!   entry later in order). mockci takes the later entry in run order, so a test mustn't depend
//!   on which entry's value wins. An empty value overwrites nothing (the run cited above).

use super::Running;
use crate::expr::{Scope, Status, Value};
use crate::matrix::{Strategy, strategy_context};
use crate::report::{JobReport, Outcome};
use crate::sim::Simulator;
use crate::workflow::Job;
use anyhow::Result;
use std::collections::BTreeMap;

impl Simulator {
    pub(super) fn run_matrix(
        &self,
        running: &mut Running,
        job: &Job,
        strategy: &Strategy,
        needs: &Value,
    ) -> Result<JobReport> {
        let scope = Scope {
            contexts: Value::object([
                ("github", running.github.clone()),
                ("needs", needs.clone()),
                ("vars", self.vars_context(None)),
                ("inputs", Value::object::<&str>([])),
            ]),
            status: Status::Success,
            cancelled: false,
            workspace: None,
        };
        let job_report = |result, error, entries: Vec<JobReport>| {
            let mut outputs = BTreeMap::new();
            for entry in &entries {
                for (name, value) in &entry.outputs {
                    if !value.is_empty() {
                        outputs.insert(name.clone(), value.clone());
                    }
                }
            }
            JobReport {
                id: job.id.clone(),
                name: job.check_name(),
                result,
                steps: Vec::new(),
                outputs,
                cache_events: Vec::new(),
                environment: None,
                image: None,
                error,
                entries,
            }
        };
        let read = strategy.entries(&scope).and_then(|entries| {
            let max_parallel = strategy.max_parallel(&scope, entries.len())?;
            Ok((entries, strategy.fail_fast(&scope)?, max_parallel))
        });
        let (entries, fail_fast, max_parallel) = match read {
            Ok(read) => read,
            Err(error) => {
                let error = format!("strategy could not be evaluated: {error:#}");
                return Ok(job_report(Outcome::Failure, Some(error), Vec::new()));
            }
        };
        let mut reports = Vec::new();
        let mut failed = false;
        for (index, entry) in entries.iter().enumerate() {
            let name = entry.job_name(&job.check_name());
            let report = if (failed && fail_fast) || running.cancelled {
                self.never_started(running, job, &name, Outcome::Cancelled)?
            } else {
                let context = strategy_context(index, entries.len(), fail_fast, max_parallel);
                self.run_job(running, job, needs, Some((index, entry)), context)?
            };
            failed |= report.result == Outcome::Failure;
            reports.push(report);
        }
        let result = if failed {
            Outcome::Failure
        } else if (reports.iter()).any(|report| report.result == Outcome::Cancelled) {
            Outcome::Cancelled
        } else {
            Outcome::Success
        };
        Ok(job_report(result, None, reports))
    }
}
