//! Approvals in CircleCI's continue plan that must stay even though the jobs between them and a
//! staying job leave.

use std::collections::{BTreeMap, BTreeSet};

/// A backstop for a config `cigen generate` would refuse (`after_approval`: stale or edited by
/// hand). An approval upstream of a job that stays, reached through jobs that leave (only an
/// `after` edge lets a staying job reach one), stays too, and that job comes to require it
/// directly: otherwise the job would run unapproved. Returns the requires each job gains.
pub fn kept(
    names: &BTreeSet<String>,
    approvals: &BTreeSet<String>,
    requires_of: &BTreeMap<String, Vec<String>>,
    leaving: &mut BTreeSet<String>,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut gained: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for job in names.iter().filter(|name| !leaving.contains(*name)) {
        let mut queue: Vec<&String> = requires_of
            .get(job)
            .into_iter()
            .flatten()
            .filter(|required| leaving.contains(*required))
            .collect();
        let mut seen = BTreeSet::new();
        while let Some(id) = queue.pop() {
            if !seen.insert(id) {
                continue;
            }
            if approvals.contains(id) {
                gained.entry(job.clone()).or_default().insert(id.clone());
            }
            // A job that stays keeps its own upstream.
            if leaving.contains(id) {
                queue.extend(requires_of.get(id).into_iter().flatten());
            }
        }
    }
    for approval in gained.values().flatten() {
        leaving.remove(approval);
    }
    gained
}
