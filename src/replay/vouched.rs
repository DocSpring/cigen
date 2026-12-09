//! The steps the replayed jobs vouch for (`vouch:`, #431): a vouch lets a job skip that cigen
//! would otherwise run every time, so the summary says how many skips rest on one.

use super::report::CommitResult;
use crate::schema::CigenConfig;
use std::collections::{BTreeMap, BTreeSet};

/// Adds the steps each job counted at this commit (ran or skipped) vouches for, by job id.
pub(super) fn note(
    config: &CigenConfig,
    result: &CommitResult,
    vouched: &mut BTreeMap<String, BTreeSet<String>>,
) {
    let counted: BTreeSet<&str> = (result.ran.iter())
        .chain(&result.skipped)
        .map(String::as_str)
        .collect();
    for id in config.jobs.keys() {
        let names = super::runs::instances(config, id)
            .map(|instances| instances.into_iter().map(|i| i.name).collect::<Vec<_>>())
            .unwrap_or_else(|_| vec![id.clone()]);
        if !names.iter().any(|name| counted.contains(name.as_str())) {
            continue;
        }
        let steps = crate::inputs::vouched_steps(config, id).unwrap_or_default();
        if steps.is_empty() {
            continue;
        }
        vouched
            .entry(id.clone())
            .or_default()
            .extend(steps.into_iter().map(|entry| entry.step));
    }
}
