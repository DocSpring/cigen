//! Why a planned job may skip while a job that needs it runs: it's in that job's `after`, or
//! that job restores its `artifacts:` from its pass.

use std::collections::BTreeSet;

/// The clauses the plan adds to planned job `id`'s reason for the jobs that have it in their
/// `after` (`(dependent, job)` pairs) and those that restore its outputs (`restores`).
pub(super) fn order_only(
    id: &str,
    after: &BTreeSet<(&str, &str)>,
    restores: &BTreeSet<(String, String)>,
) -> String {
    let mut reason = String::new();
    let after_of: Vec<String> = after
        .iter()
        .filter(|(_, job)| *job == id)
        .map(|(dependent, _)| format!("`{dependent}`"))
        .collect();
    if !after_of.is_empty() {
        let (consume, they) = if after_of.len() == 1 {
            ("consumes", "it runs")
        } else {
            ("consume", "they run")
        };
        reason.push_str(&format!(
            "; it's in the `after` of {}, which {consume} nothing from it, so it can skip while {they}",
            after_of.join(" and ")
        ));
    }
    let restored_by: Vec<String> = restores
        .iter()
        .filter(|(_, job)| job == id)
        .map(|(dependent, _)| format!("`{dependent}`"))
        .collect();
    if !restored_by.is_empty() {
        let (restore, they) = if restored_by.len() == 1 {
            ("restores", "it runs")
        } else {
            ("restore", "they run")
        };
        reason.push_str(&format!(
            "; {} {restore} its `artifacts:` from its pass, so it can skip while {they}",
            restored_by.join(" and ")
        ));
    }
    reason
}
