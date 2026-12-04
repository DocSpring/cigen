//! The order a workflow's jobs run in: those that pass their branch filters, in `requires`
//! order.

use super::config::{Workflow, WorkflowJob};
use anyhow::{Result, bail};
use std::collections::{BTreeMap, BTreeSet};

/// The workflow's jobs that pass their branch filters, in `requires` order (alphabetical
/// among jobs ready at the same time).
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
    for entry in included.values() {
        for need in &entry.requires {
            if !by_name.contains_key(need.as_str()) {
                bail!(
                    "`{}` requires `{need}`, which isn't in the workflow",
                    entry.name
                );
            }
            if !included.contains_key(need.as_str()) {
                bail!(
                    "`{}` requires `{need}`, which the branch filters leave out: mockci doesn't model that",
                    entry.name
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
                    && e.requires.iter().all(|r| done.contains(r.as_str()))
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
