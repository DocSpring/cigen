//! `cigen plan` run locally: what the GitHub planner would do with each job, read-only and
//! without the store. The Actions cache can't be read from a laptop, so a planned job's verdict
//! is "looks up" its pass key, never "skips": it skips only if a pass is recorded under that key
//! and every job that needs it skips too.
//!
//! The jobs and the planned set come from the same code the GitHub provider generates from
//! (`expand_instances`, the modules, `config_to_proto`, [`super::unplanned_reason`]), and the
//! hashes from `cigen hash --job`'s, so the local plan names the keys CI looks up.

use super::{SELF_DECIDED, install_job, pass_key, workflow_planning};
use crate::plugin::protocol::JobDefinition;
use anyhow::Result;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

mod reasons;
mod render;
mod workflows;
pub use render::render;
pub use workflows::{github_workflows, only_scheduled};

/// What a job does in the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// It gets a runner whatever the store holds.
    Runs,
    /// The planner looks its pass up under `key`: it runs unless one is there, and runs anyway
    /// if a job in `runs_if` runs.
    LooksUp,
    /// Its own `if` calls `failure()`, `always()` or `cancelled()`, so it decides when it runs.
    DecidesItself,
}

impl Verdict {
    fn label(self) -> &'static str {
        match self {
            Self::Runs => "runs",
            Self::LooksUp => "looks up",
            Self::DecidesItself => "decides itself",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JobPlan {
    /// The name the job is generated as
    pub id: String,
    /// The job in the config (an instance of a cigen `matrix:` job shares its config id)
    pub config_id: String,
    /// Whether `cigen_plan` plans it (its decide step's `--github-job`s)
    pub planned: bool,
    /// The matrix entry of an instance of a cigen `matrix:` job
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matrix: Option<serde_json::Value>,
    /// The hash `cigen hash --job` gives it; None when it has no inputs to hash
    pub hash: Option<String>,
    /// The key its pass is looked up under, when it's looked up
    pub key: Option<String>,
    pub verdict: Verdict,
    /// The jobs that need it and might run: if one does, it runs too
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub runs_if: Vec<String>,
    pub reason: String,
    pub needs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkflowPlan {
    pub name: String,
    /// Whether the workflow gets a planner (`cigen_plan` and its gate)
    pub planner: bool,
    /// Its jobs, each after the jobs it needs
    pub jobs: Vec<JobPlan>,
}

/// A job's hash: what `cigen hash --job` gives, or why it can't hash.
pub type Hashed = std::result::Result<String, String>;

/// The reason given for a job that would skip, in a workflow that only runs on a schedule.
pub const SCHEDULED: &str =
    "the workflow runs only on `schedule`, and a scheduled run runs every job";

/// The plan for one workflow's jobs (as [`github_workflows`] gives them), with each job's hash
/// by name (only jobs with a skip flow need one). `install` is the config id `cigen_install`
/// names, or None when jobs install a release. `scheduled` says the workflow runs only on a
/// schedule ([`only_scheduled`]).
pub fn plan_workflow(
    name: &str,
    jobs: &[JobDefinition],
    install: Option<&str>,
    hashes: &BTreeMap<String, Hashed>,
    scheduled: bool,
) -> Result<WorkflowPlan> {
    let install_job = install_job(jobs, install)?;
    // Every job a job waits for: its own `needs`, then the install job, as the planner reads it.
    let needs: BTreeMap<&str, Vec<&str>> = jobs
        .iter()
        .map(|job| {
            let mut needs: Vec<&str> = job.needs.iter().map(String::as_str).collect();
            if let Some(install) = install_job
                && job.id != install
                && !needs.contains(&install)
            {
                needs.push(install);
            }
            // And each job it downloads from only across an `after`, as `--needs` gives it.
            for producer in super::downloads_across_after(job, jobs) {
                if !needs.contains(&producer) {
                    needs.push(producer);
                }
            }
            (job.id.as_str(), needs)
        })
        .collect();
    let reasons = workflow_planning(jobs, install_job)?.reasons;
    let planned: BTreeSet<&str> = reasons
        .iter()
        .filter(|(_, reason)| reason.is_none())
        .map(|(id, _)| *id)
        .collect();
    let hash = |id: &str| hashes.get(id).cloned();
    // `(job, a job in its after)`: it consumes nothing from that job, which needn't run with it.
    let after: BTreeSet<(&str, &str)> = jobs
        .iter()
        .flat_map(|job| {
            job.after
                .iter()
                .map(move |after| (job.id.as_str(), after.as_str()))
        })
        .collect();
    // `(job, a need whose artifacts it restores)`: the job restores the need's outputs from its
    // pass where the plan skips it, so the need needn't run with it either (`planning::restored`,
    // the edges GitHub's planner gets as `--restores`).
    let restores = super::restored::edges(jobs, install_job, &|id| planned.contains(id));
    // The dependents that make `id` run when they run: those that need it, not just after it, and
    // that don't restore its outputs.
    let forcing = |id: &str, dependent: &str, needs: &Vec<&str>| {
        needs.contains(&id)
            && !after.contains(&(dependent, id))
            && !restores.contains(&(dependent.to_string(), id.to_string()))
    };

    // As `--github-decide` reads them: the jobs it doesn't plan, but for those whose own `if`
    // decides, always run, as does a planned job that can't hash (its key is never recorded).
    let mut running: BTreeMap<&str, String> = BTreeMap::new();
    for (id, reason) in &reasons {
        match reason {
            Some(reason) if *reason != SELF_DECIDED => {
                let job = jobs
                    .iter()
                    .find(|job| job.id == *id)
                    .expect("a workflow job");
                running.insert(id, super::reason_text(reason, job, jobs, install_job));
            }
            Some(_) => {}
            None => {
                if let Some(Err(error)) = hash(id) {
                    running.insert(id, format!("cigen can't hash it, so it runs: {error}"));
                }
            }
        }
    }
    // Not one that runs only when something failed or was cancelled: it never runs on a green
    // run, so it makes nothing it needs run (as `cigen plan-github` leaves out its edges).
    let decides_itself = |id: &str| {
        reasons
            .get(id)
            .is_some_and(|reason| *reason == Some(SELF_DECIDED))
            && !jobs.iter().any(|job| {
                job.id == id
                    && super::condition::configured_condition(job)
                        .ok()
                        .flatten()
                        .is_some_and(|own| super::condition::runs_only_on_failure_or_cancel(&own))
            })
    };
    // A planned job runs if a job that needs it runs. So does a job whose own `if` decides for
    // itself, as far as the jobs it needs go: a running job that needs it may read what they
    // made, through it (`decide::running`). Repeat until nothing changes.
    let mut through: BTreeSet<&str> = BTreeSet::new();
    loop {
        let runs = |id: &str| running.contains_key(id) || through.contains(id);
        let forced = |id: &str| {
            needs
                .iter()
                .find(|(dependent, needs)| forcing(id, dependent, needs) && runs(dependent))
                .map(|(dependent, _)| *dependent)
        };
        let mut changed = Vec::new();
        for id in planned.iter().filter(|id| !running.contains_key(*id)) {
            if let Some(dependent) = forced(id) {
                changed.push((*id, format!("`{dependent}` needs it and runs")));
            }
        }
        let reached: Vec<&str> = reasons
            .keys()
            .copied()
            .filter(|id| decides_itself(id) && !through.contains(id) && forced(id).is_some())
            .collect();
        if changed.is_empty() && reached.is_empty() {
            break;
        }
        running.extend(changed);
        through.extend(reached);
    }
    // The planned jobs that make `id` run when they run: those that need it, and those that need
    // a job whose own `if` decides for itself that needs it, through any number of such jobs.
    let runs_if_of = |id: &str| -> Vec<String> {
        let mut found = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut queue = vec![id];
        while let Some(job) = queue.pop() {
            for (dependent, needs) in &needs {
                if !forcing(job, dependent, needs) {
                    continue;
                }
                if planned.contains(*dependent) {
                    found.insert(dependent.to_string());
                } else if decides_itself(dependent) && seen.insert(*dependent) {
                    queue.push(dependent);
                }
            }
        }
        found.into_iter().collect()
    };

    let mut plans = Vec::new();
    for id in topological(jobs, &needs) {
        let job = jobs
            .iter()
            .find(|job| job.id == id)
            .expect("ordered jobs are the workflow's");
        // Each entry of GitHub's own matrix hashes with its entry, so the job's own hash is
        // none CI uses, except as the pass of a planned matrix, all its entries as one.
        let matrix = super::runs_github_matrix(job);
        let hash_value = hash(id)
            .and_then(|hashed| hashed.ok())
            .filter(|_| !matrix || planned.contains(id));
        let (verdict, key, runs_if, reason) = if let Some(reason) = running.get(id) {
            // A `skip: in_job` job checks its own pass once it has a runner, under a key that
            // holds the runner's OS and architecture.
            let in_job = reasons[id] == Some("`skip: in_job`");
            let key = hash_value
                .as_ref()
                .filter(|_| in_job && job.skip_flow)
                .map(|hash| format!("job-skip-<runner.os>-<runner.arch>-{id}-{hash}"));
            let reason = if key.is_some() {
                format!(
                    "{reason}: it starts, then skips its steps if a pass is recorded under its key"
                )
            } else if in_job && job.skip_flow && job.extra.contains_key("strategy") {
                format!(
                    "{reason}: each entry of its GitHub matrix starts, then skips its steps if a pass is recorded under its own key"
                )
            } else if in_job && !job.skip_flow {
                super::reason_text(super::no_skip_flow_reason(job), job, jobs, install_job)
            } else {
                reason.clone()
            };
            (Verdict::Runs, key, Vec::new(), reason)
        } else if reasons[id] == Some(SELF_DECIDED) {
            (
                Verdict::DecidesItself,
                None,
                Vec::new(),
                SELF_DECIDED.into(),
            )
        } else {
            let runs_if = runs_if_of(id);
            let mut reason = "runs unless a pass is recorded under its key".to_string();
            if !runs_if.is_empty() {
                let names: Vec<String> = runs_if.iter().map(|name| format!("`{name}`")).collect();
                reason.push_str(&format!(
                    ", and runs anyway if {} runs (it needs this job)",
                    names.join(" or ")
                ));
            }
            reason.push_str(&reasons::order_only(id, &after, &restores));
            if matrix {
                reason.push_str(
                    "; its pass covers every entry of its GitHub matrix, and when it runs, each \
                     entry skips its steps if a pass is recorded under its own key",
                );
            }
            let key = hash_value.as_ref().map(|hash| pass_key(id, hash));
            (Verdict::LooksUp, key, runs_if, reason)
        };
        // A scheduled run never skips, in the planner or in the job.
        let (verdict, key, runs_if, reason) = if scheduled && key.is_some() {
            (Verdict::Runs, None, Vec::new(), SCHEDULED.to_string())
        } else {
            (verdict, key, runs_if, reason)
        };
        plans.push(JobPlan {
            id: id.to_string(),
            config_id: job.config_id.clone(),
            planned: planned.contains(id),
            matrix: (!job.matrix_entry.is_empty())
                .then(|| serde_json::from_str(&job.matrix_entry).ok())
                .flatten(),
            hash: hash_value,
            key,
            verdict,
            runs_if,
            reason,
            needs: needs[id].iter().map(|need| need.to_string()).collect(),
        });
    }
    Ok(WorkflowPlan {
        name: name.to_string(),
        planner: !planned.is_empty(),
        jobs: plans,
    })
}

/// The workflow's job ids, each after every job it needs that's in the workflow, ties by name.
/// A cycle (which the config loader rejects) ends with the jobs left, by name.
fn topological<'a>(jobs: &'a [JobDefinition], needs: &BTreeMap<&str, Vec<&str>>) -> Vec<&'a str> {
    let mut left: BTreeSet<&str> = jobs.iter().map(|job| job.id.as_str()).collect();
    let mut order = Vec::new();
    while !left.is_empty() {
        let ready: Vec<&str> = left
            .iter()
            .copied()
            .filter(|id| needs[id].iter().all(|need| !left.contains(need)))
            .collect();
        let ready = if ready.is_empty() {
            left.iter().copied().collect()
        } else {
            ready
        };
        for id in ready {
            left.remove(id);
            order.push(id);
        }
    }
    order
}

#[cfg(test)]
mod tests;
