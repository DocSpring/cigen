//! The job graph's edges once the jobs are read: siblings' short names, and `after` folded
//! into `needs`.

use crate::schema::Job;
use std::collections::{BTreeMap, BTreeSet};

/// A job in a nested directory can name a sibling without its directory: `needs: [compile]`
/// in `build/test` means `build/compile` when that exists.
pub(super) fn resolve_sibling_needs(jobs: &mut BTreeMap<String, Job>, broken: &BTreeSet<String>) {
    let ids: Vec<String> = jobs.keys().chain(broken).cloned().collect();
    for (id, job) in jobs.iter_mut() {
        let Some((dir, _)) = id.rsplit_once('/') else {
            continue;
        };
        for need in job.needs.iter_mut().chain(job.after.iter_mut()) {
            let sibling = format!("{dir}/{need}");
            if !ids.contains(need) && ids.contains(&sibling) {
                *need = sibling;
            }
        }
    }
}

/// Adds each job's `after` to its `needs`, once checked: an `after` job is waited for, generated
/// and hashed exactly like a need. Only the planner's closure, and the checks that the job
/// consumes nothing from it, read `after` on its own.
pub(super) fn merge_after(jobs: &mut BTreeMap<String, Job>) {
    for job in jobs.values_mut() {
        for after in &job.after {
            if !job.needs.contains(after) {
                job.needs.push(after.clone());
            }
        }
    }
}
