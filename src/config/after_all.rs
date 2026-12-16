//! `after_all`: a job that waits for every other job in its workflow (a deploy, an approval, a
//! notice that the run passed). Loading resolves it into the job's `after`, so the planner,
//! generation and hashing see an ordinary `after` list, and jobs the plan skips drop out of the
//! wait as any `after` job does.

use crate::schema::Job;
use std::collections::{BTreeMap, BTreeSet};

/// Adds to each `after_all` job's `after` every job of its workflow except itself, other
/// `after_all` jobs, jobs with `gates: false`, CircleCI approval jobs, `when_placed` jobs (left out
/// of pipelines that place nothing, so nothing may wait for them), jobs it already needs or waits
/// for, and jobs that need or wait for it, directly or through others (which would make a cycle).
/// The added jobs come in sorted order, after the ones written.
pub(crate) fn resolve(jobs: &mut BTreeMap<String, Job>) {
    let waiting: Vec<String> = jobs
        .iter()
        .filter(|(_, job)| job.after_all)
        .map(|(id, _)| id.clone())
        .collect();
    if waiting.is_empty() {
        return;
    }
    // Who needs or waits for each job, before anything is added.
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (id, job) in jobs.iter() {
        for need in job.needs.iter().chain(&job.after) {
            dependents
                .entry(need.as_str())
                .or_default()
                .push(id.as_str());
        }
    }
    let mut additions: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for id in &waiting {
        let job = &jobs[id];
        let downstream = downstream(id, &dependents);
        let added = jobs
            .iter()
            .filter(|(other_id, other)| {
                *other_id != id
                    && other.workflow == job.workflow
                    && !other.after_all
                    && other.gates != Some(false)
                    && !crate::skip_flow::is_approval(other)
                    && other.when_placed.is_empty()
                    && !job.needs.contains(other_id)
                    && !job.after.contains(other_id)
                    && !downstream.contains(other_id.as_str())
            })
            .map(|(other_id, _)| other_id.clone())
            .collect();
        additions.insert(id.clone(), added);
    }
    for (id, added) in additions {
        if let Some(job) = jobs.get_mut(&id) {
            job.after.extend(added.iter().cloned());
            job.after_all_added = added;
        }
    }
}

/// Every job that needs or waits for `id`, directly or through others.
fn downstream<'a>(id: &'a str, dependents: &BTreeMap<&'a str, Vec<&'a str>>) -> BTreeSet<&'a str> {
    let mut found = BTreeSet::new();
    let mut queue = vec![id];
    while let Some(next) = queue.pop() {
        for dependent in dependents.get(next).into_iter().flatten() {
            if found.insert(*dependent) {
                queue.push(dependent);
            }
        }
    }
    found
}

/// The warning's code for an `after_all` job left nothing to wait for, stable for `--format json`.
pub const WAITS_FOR_NOTHING: &str = "after_all_waits_for_nothing";
/// The warning's code for `gates: false` on a job no `after_all` job could wait for.
pub const UNSEEN_GATES: &str = "gates_false_unseen";

/// Warnings, as `(code, message)` in job order: an `after_all` job that added no job to its
/// wait (every other job is excluded or already listed), and a `gates: false` job in a workflow
/// with no `after_all` job, where the key does nothing.
pub fn warnings(config: &crate::schema::CigenConfig) -> Vec<(&'static str, String)> {
    let mut warnings = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        if job.after_all && job.after_all_added.is_empty() {
            warnings.push((
                WAITS_FOR_NOTHING,
                format!(
                    "job `{id}` sets `after_all`, but workflow `{workflow}` has no other job for it to wait for: every other job is an approval, sets `after_all` or `gates: false`, needs `{id}`, or is in its `needs` or `after` already. Remove `after_all`, or `gates: false` from a job it should wait for"
                ),
            ));
        }
        let seen = config
            .jobs
            .values()
            .any(|other| other.after_all && other.workflow == job.workflow);
        if job.gates == Some(false) && !seen {
            warnings.push((
                UNSEEN_GATES,
                format!(
                    "job `{id}` sets `gates: false`, but no job in workflow `{workflow}` sets `after_all`, so it does nothing: remove it"
                ),
            ));
        }
    }
    warnings
}
