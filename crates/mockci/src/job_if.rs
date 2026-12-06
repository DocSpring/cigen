//! Whether a job runs: its `if` (or the implicit `success()`), evaluated over the results of
//! every job it depends on, directly or not, and whether the run was cancelled.

use crate::expr::{self, Scope, Status, Value};
use crate::report::{JobReport, Outcome};
use crate::workflow::{self, Workflow};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};

/// Whether `job` runs, given the reports of the jobs before it.
pub(crate) fn should_run(
    workflow: &Workflow,
    job: &workflow::Job,
    needs: &Value,
    reports: &BTreeMap<String, JobReport>,
    github: &Value,
    vars: &Value,
    cancelled: bool,
) -> Result<bool> {
    // GitHub's implicit `success()` looks at the whole dependency chain, not only `needs`: "a
    // failure or skip applies to all jobs in the dependency chain from the point of failure
    // or skip onwards" (the Using jobs docs, "Defining prerequisite jobs"). A job whose
    // need succeeded under `always()`, after that need's own need failed, still doesn't run
    // without a status function of its own.
    let results: Vec<Outcome> = ancestors(workflow, job)
        .iter()
        .map(|ancestor| reports[ancestor.as_str()].result)
        .collect();
    let scope = Scope {
        contexts: Value::object([
            ("github", github.clone()),
            ("needs", needs.clone()),
            ("vars", vars.clone()),
            ("inputs", Value::object::<&str>([])),
        ]),
        // "If you have a chain of dependent jobs, `failure()` returns `true` if any ancestor
        // job fails" (the expressions docs); a skipped or cancelled ancestor makes neither
        // `success()` nor `failure()` true (a `failure()` job after a cancelled one was
        // cancelled in the run MOCK_CI.md cites). In a cancelled run `success()` is false, so
        // only a job whose `if` has `always()` or `cancelled()` still runs.
        status: if results.contains(&Outcome::Failure) {
            Status::Failure
        } else if !cancelled && results.iter().all(|result| *result == Outcome::Success) {
            Status::Success
        } else {
            Status::Incomplete
        },
        cancelled,
        workspace: None,
    };
    expr::evaluate_condition(job.condition.as_deref(), &scope)
        .with_context(|| format!("in the `if` of job `{}`", job.id))
}

/// Every job `job` depends on, directly or through other jobs.
fn ancestors(workflow: &Workflow, job: &workflow::Job) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut queue: Vec<&String> = job.needs.iter().collect();
    while let Some(need) = queue.pop() {
        if seen.insert(need.clone()) {
            queue.extend(&workflow.jobs[need].needs);
        }
    }
    seen
}
