//! The needs a job may run without (DIRECTION.md, "Restoring a skipped producer's outputs"): a
//! need with `artifacts:`, from which the job consumes nothing else. When the plan skips such a
//! need while the job runs, the job restores the need's outputs from the need's pass record and
//! fails if one is missing, so the need's skip costs nothing. Anything else the job takes from it
//! (a `needs.<job>` read, a download, a cache, a workspace), or from a job upstream of it that
//! only it keeps running, is read as for an `after` edge (`reasons`), and keeps the need running.
//! So does anything a job downstream of the job takes from them: when that job runs, the job
//! runs, and the need may skip under both. The restored needs are checked as a set, since all of
//! them may skip at once: a job upstream of two of them that only they keep running skips with
//! both, though either alone would keep it running for the other.

use super::scan::Uses;
use super::{producers, reasons};
use crate::schema::CigenConfig;
use std::collections::BTreeSet;

/// The needs of `dependent_id` in the expanded `config` (one job per instance, modules expanded
/// for `provider`) whose `artifacts:` it may restore in place of running them.
pub fn restored_needs(config: &CigenConfig, provider: &str, dependent_id: &str) -> Vec<String> {
    let Some(dependent) = config.jobs.get(dependent_id) else {
        return Vec::new();
    };
    let has_artifacts = |need: &String| {
        config
            .jobs
            .get(need)
            .is_some_and(|producer| !producer.artifacts.is_empty())
    };
    if !dependent.needs.iter().any(has_artifacts) {
        return Vec::new();
    }
    // The dependent, and every job downstream of it: one that runs runs the dependent, and so
    // may find the need skipped too.
    let consumers: Vec<Uses> = downstream(config, dependent_id)
        .iter()
        .map(|id| Uses::of(&config.jobs[id.as_str()], provider))
        .collect();
    // Start from every candidate and drop the ones that fail, checked with every edge still in
    // the set read as order-only, until no more fail. Each need left passes with all the others
    // skipped at once. Two needs that would each be safe alone may fail together and both be
    // dropped: that's on purpose. Keeping one of them would mean choosing which, and the result
    // would then depend on the needs' order; dropping both only costs a run.
    let mut restored: Vec<&str> = dependent
        .needs
        .iter()
        .filter(|need| !dependent.after.contains(*need))
        .filter(|need| has_artifacts(need))
        .map(String::as_str)
        .collect();
    loop {
        let kept: Vec<&str> = restored
            .iter()
            .copied()
            .filter(|need| {
                let producer = &config.jobs[*need];
                let producers = producers(config, provider, dependent_id, need, &restored);
                consumers.iter().all(|used| {
                    reasons(config, provider, used, &producers, need, producer).is_empty()
                })
            })
            .collect();
        if kept.len() == restored.len() {
            return kept.into_iter().map(String::from).collect();
        }
        restored = kept;
    }
}

/// `start` and every job that needs it (or has it in its `after`), directly or not.
fn downstream(config: &CigenConfig, start: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut queue = vec![start.to_string()];
    while let Some(id) = queue.pop() {
        if !found.insert(id.clone()) {
            continue;
        }
        queue.extend(
            config
                .jobs
                .iter()
                .filter(|(_, job)| job.needs.contains(&id) || job.after.contains(&id))
                .map(|(other, _)| other.clone()),
        );
    }
    found
}

#[cfg(test)]
#[path = "restores_tests.rs"]
mod tests;
