//! The order a workflow's jobs run in: those that pass their branch filters, in `requires`
//! order.

use super::config::{Workflow, WorkflowJob};
use anyhow::{Result, bail};
use std::collections::{BTreeMap, BTreeSet};

/// The workflow's jobs that pass their branch filters, in `requires` order (alphabetical
/// among jobs ready at the same time). A required job the filters leave out is ignored, as
/// CircleCI ignores it, unless the filters leave out every job a job requires: then that job
/// doesn't run either.
pub fn order<'a>(workflow: &'a Workflow, branch: &str) -> Result<Vec<&'a WorkflowJob>> {
    let mut by_name = BTreeMap::new();
    for entry in &workflow.jobs {
        if by_name.insert(entry.name.as_str(), entry).is_some() {
            bail!("two jobs are named `{}`: give one a `name`", entry.name);
        }
    }
    let mut included = BTreeMap::new();
    for (name, entry) in &by_name {
        if passes(entry, branch)? {
            included.insert(*name, *entry);
        }
    }
    // A job all of whose requirements the filters leave out doesn't run either, and neither
    // do the jobs that then lose all of theirs.
    loop {
        let orphaned: Vec<&str> = included
            .iter()
            .filter(|(_, entry)| {
                !entry.requires.is_empty()
                    && entry
                        .requires
                        .iter()
                        .all(|need| !included.contains_key(need.job.as_str()))
            })
            .map(|(name, _)| *name)
            .collect();
        if orphaned.is_empty() {
            break;
        }
        for name in orphaned {
            included.remove(name);
        }
    }
    for entry in by_name.values() {
        for need in &entry.requires {
            if !by_name.contains_key(need.job.as_str()) {
                bail!(
                    "`{}` requires `{}`, which isn't in the workflow",
                    entry.name,
                    need.job
                );
            }
        }
    }
    let mut done = BTreeSet::new();
    let mut ordered = Vec::new();
    while ordered.len() < included.len() {
        let ready: Vec<_> = included
            .values()
            .filter(|e| {
                !done.contains(e.name.as_str())
                    && e.requires.iter().all(|r| {
                        done.contains(r.job.as_str()) || !included.contains_key(r.job.as_str())
                    })
            })
            .copied()
            .collect();
        if ready.is_empty() {
            bail!("the jobs' `requires` form a cycle");
        }
        for entry in ready {
            done.insert(entry.name.as_str());
            ordered.push(entry);
        }
    }
    Ok(ordered)
}

fn passes(entry: &WorkflowJob, branch: &str) -> Result<bool> {
    for pattern in entry.branches_only.iter().chain(&entry.branches_ignore) {
        if pattern.starts_with('/') {
            bail!(
                "`{}`: mockci doesn't model regular expressions in branch filters (`{pattern}`)",
                entry.name
            );
        }
    }
    let only = entry.branches_only.is_empty() || entry.branches_only.iter().any(|b| b == branch);
    Ok(only && !entry.branches_ignore.iter().any(|b| b == branch))
}
