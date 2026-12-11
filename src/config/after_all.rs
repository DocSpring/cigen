//! `after_all`: a job that waits for every other job in its workflow (a deploy, an approval, a
//! notice that the run passed). Loading resolves it into the job's `after`, so the planner,
//! generation and hashing see an ordinary `after` list, and jobs the plan skips drop out of the
//! wait as any `after` job does.

use crate::schema::Job;
use std::collections::{BTreeMap, BTreeSet};

/// Adds to each `after_all` job's `after` every job of its workflow except itself, other
/// `after_all` jobs, jobs with `gates: false`, CircleCI approval jobs, jobs it already needs or
/// waits for, and jobs that need or wait for it, directly or through others (which would make a
/// cycle). The added jobs come in sorted order, after the ones written.
pub(super) fn resolve(jobs: &mut BTreeMap<String, Job>) {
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
