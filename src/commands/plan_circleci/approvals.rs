//! Approvals in CircleCI's continue plan that must stay even though the jobs between them and a
//! staying job leave.

use std::collections::{BTreeMap, BTreeSet};

/// A backstop for a config `cigen generate` would refuse (`after_approval`: stale or edited by
/// hand). An approval upstream of a job that stays, reached through a job that leaves (only an
/// `after` edge lets a staying job reach one) and then through any jobs, stays too, and that
/// job comes to require it directly: otherwise the job would run unapproved. Returns the requires each job gains.
///
/// A job in `off` leaves because the pipeline leaves it out (`triggers:`, `changed_from_main`), not
/// because it passed: the walk never goes through one, since what's above it holds back only the
/// jobs that aren't in this pipeline (#839). A staying job reaches one only through `after`.
pub fn kept(
    names: &BTreeSet<String>,
    approvals: &BTreeSet<String>,
    requires_of: &BTreeMap<String, Vec<String>>,
    off: &BTreeSet<String>,
    leaving: &mut BTreeSet<String>,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut gained: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for job in names.iter().filter(|name| !leaving.contains(*name)) {
        let mut queue: Vec<&String> = requires_of
            .get(job)
            .into_iter()
            .flatten()
            .filter(|required| leaving.contains(*required) && !off.contains(*required))
            .collect();
        let mut seen = BTreeSet::new();
        while let Some(id) = queue.pop() {
            if off.contains(id) || !seen.insert(id) {
                continue;
            }
            if approvals.contains(id) {
                gained.entry(job.clone()).or_default().insert(id.clone());
            }
            // On through jobs that stay too: one that waits on an approval no longer holds this
            // job back once the leaving job between them is gone. Keeping more approvals than
            // needed only waits for an approval that was coming anyway.
            queue.extend(requires_of.get(id).into_iter().flatten());
        }
    }
    for approval in gained.values().flatten() {
        leaving.remove(approval);
    }
    gained
}
