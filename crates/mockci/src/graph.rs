//! The job graph of a workflow: the order jobs run in, the `needs` context, and the jobs that
//! depend on others (what "re-run failed jobs" runs again).

use crate::expr::Value;
use crate::report::JobReport;
use crate::workflow::Workflow;
use anyhow::{Result, bail};
use std::collections::{BTreeMap, BTreeSet};

/// Jobs in dependency order, alphabetical among jobs that are ready at the same time.
pub(crate) fn job_order(workflow: &Workflow) -> Result<Vec<String>> {
    let mut done = BTreeSet::new();
    let mut order = Vec::new();
    while order.len() < workflow.jobs.len() {
        let ready: Vec<String> = workflow
            .jobs
            .values()
            .filter(|job| {
                !done.contains(&job.id) && job.needs.iter().all(|need| done.contains(need))
            })
            .map(|job| job.id.clone())
            .collect();
        if ready.is_empty() {
            bail!("the jobs' `needs` form a cycle");
        }
        for id in ready {
            done.insert(id.clone());
            order.push(id);
        }
    }
    Ok(order)
}

pub(crate) fn needs_context(needs: &[String], reports: &BTreeMap<String, JobReport>) -> Value {
    Value::object(needs.iter().map(|need| {
        let report = &reports[need];
        let outputs = report
            .outputs
            .iter()
            .map(|(k, v)| (k.clone(), Value::string(v.clone())));
        (
            need.clone(),
            Value::object([
                ("result", Value::string(report.result.as_str())),
                ("outputs", Value::object(outputs)),
            ]),
        )
    }))
}

/// `jobs` and every job that needs one of them, directly or through other jobs.
pub(crate) fn with_dependents(workflow: &Workflow, jobs: &BTreeSet<String>) -> BTreeSet<String> {
    let mut all = jobs.clone();
    loop {
        let more: Vec<String> = workflow
            .jobs
            .values()
            .filter(|job| !all.contains(&job.id) && job.needs.iter().any(|need| all.contains(need)))
            .map(|job| job.id.clone())
            .collect();
        if more.is_empty() {
            return all;
        }
        all.extend(more);
    }
}
