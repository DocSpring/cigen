//! The steps the replayed jobs trust (`trust_inputs`) or set aside (`strict_inputs: false`): each
//! lets a job skip that cigen would otherwise run every time, so the summary says how many skips
//! rest on one.

use super::report::CommitResult;
use crate::inputs::trust::Handling;
use crate::schema::CigenConfig;
use std::collections::{BTreeMap, BTreeSet};

/// Adds the steps and keys each job counted at this commit (ran or skipped) trusts or sets aside,
/// by job id, as the config alone shows them.
pub(super) fn note(
    config: &CigenConfig,
    result: &CommitResult,
    trusted: &mut BTreeMap<String, BTreeSet<String>>,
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
        let Ok((refusals, _)) = crate::inputs::refusals(config, id, None) else {
            continue;
        };
        let steps: BTreeSet<String> = (refusals.into_iter())
            .filter(|refusal| refusal.handling != Handling::Refused)
            .map(|refusal| refusal.origin.at.join("."))
            .collect();
        if !steps.is_empty() {
            trusted.entry(id.clone()).or_default().extend(steps);
        }
    }
}
