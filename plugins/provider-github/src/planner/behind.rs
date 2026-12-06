//! Checks of the jobs behind a need whose `if` decides for itself (#272).
//!
//! A planned or guarded job's condition replaces GitHub's implicit `success()`, which covers
//! every job a job waits for, directly or not, with clauses for its direct needs. A need whose
//! `if` decides for itself (`always()`, a planned `!cancelled()` downloader) can succeed after a
//! job behind it failed, and GitHub's `needs` context shows a job only its own needs. So for each
//! such need the workflow gets a `cigen_behind_<need>` job:
//! - It needs every job behind that need, and never `cigen_plan`: a planner that fails or times
//!   out still runs every job (`gate.rs`), and a check that read it would skip them.
//! - It runs only when one of them failed or was cancelled, and then fails. On a green run it's
//!   skipped and takes no runner.
//! - A job after the need waits for it and runs only when it was skipped.
//!
//! A planned job the plan skipped reads `skipped`, which isn't a failure. One check job per need,
//! whatever reads it, keeps the conditions and `needs` after it short: a clause per job behind
//! took a wide workflow past GitHub's size limit.
use super::{Planning, bash_steps, condition};
use crate::context::Context;
use anyhow::{Result, bail};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeSet;

const PREFIX: &str = "cigen_behind_";

/// The check job of the jobs behind `need`.
pub(super) fn check_job(need: &str) -> String {
    format!("{PREFIX}{need}")
}

/// The clause a job after `need` gets: no job behind `need` failed or was cancelled.
pub(super) fn clause(need: &str) -> String {
    format!("needs.{}.result == 'skipped'", check_job(need))
}

impl<'a> Planning<'a> {
    /// `job`'s direct needs, by generated id, whose own `if` decides for itself and that wait for
    /// other jobs.
    pub(super) fn deciding_needs(&self, job: &'a JobDefinition) -> Vec<&'a str> {
        let mut found = BTreeSet::new();
        for need in self.needs(job) {
            for candidate in self
                .jobs
                .iter()
                .filter(|candidate| candidate.id == need || candidate.config_id == need)
            {
                let decides = condition::configured_condition(candidate)
                    .ok()
                    .flatten()
                    .is_some_and(|own| condition::decides_itself(&own));
                if decides && !self.all_needs(candidate).is_empty() {
                    found.insert(candidate.id.as_str());
                }
            }
        }
        found.into_iter().collect()
    }

    /// The check jobs the rendered jobs' conditions read (`set_condition` notes them), by name.
    pub(crate) fn behind_jobs(&self, context: &Context) -> Result<Vec<(String, Mapping)>> {
        let checked = self.checked.borrow();
        let mut jobs = Vec::new();
        for need in checked.iter() {
            let name = check_job(need);
            if self.jobs.iter().any(|job| job.id == name) {
                bail!(
                    "job '{name}' has a name cigen gives a job it adds to a workflow with `skip: planner` (it checks the jobs behind '{need}'): rename it"
                );
            }
            let job = self
                .jobs
                .iter()
                .find(|job| job.id == *need)
                .expect("a checked need is a workflow job");
            let needs: Vec<Value> = self
                .all_needs(job)
                .into_iter()
                .map(|id| id.into())
                .collect();
            let mut step = Mapping::new();
            step.insert(
                "name".into(),
                format!("Fail: a job behind {need} failed").into(),
            );
            step.insert(
                "run".into(),
                format!(
                    "echo \"A job behind '{need}' failed or was cancelled, so the jobs after '{need}' skip, as GitHub skips a job behind a failure\" >&2\nexit 1\n"
                )
                .into(),
            );
            let mut rendered = Mapping::new();
            rendered.insert("needs".into(), Value::Sequence(needs));
            rendered.insert(
                "if".into(),
                "${{ !cancelled() && (contains(needs.*.result, 'failure') || contains(needs.*.result, 'cancelled')) }}"
                    .into(),
            );
            rendered.insert("runs-on".into(), context.planner_runs_on(self.workflow()));
            rendered.insert("steps".into(), Value::Sequence(vec![Value::Mapping(step)]));
            bash_steps(&mut rendered);
            jobs.push((name, rendered));
        }
        Ok(jobs)
    }
}
