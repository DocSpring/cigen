//! Which jobs may be missing when a dependent runs and a job it doesn't make run skips.

use crate::schema::CigenConfig;
use std::collections::BTreeSet;

/// The jobs whose uploads, saves, persists and approvals may be missing when `dependent_id` runs and `after_id`
/// skips, each with how to name it: `after_id` itself, and every job it needs, directly or not,
/// that the dependent doesn't make run through a consuming need of its own (or, on CircleCI, an
/// approval in an `after`, which stays while its job runs). The dependent's edges to the jobs in
/// `order_only` never count as consuming: `after_id` itself, and every need it restores together
/// with it (`restores.rs`), since all of them may skip at once while it runs.
pub(super) fn producers(
    config: &CigenConfig,
    provider: &str,
    dependent_id: &str,
    after_id: &str,
    order_only: &[&str],
) -> Vec<(String, String)> {
    let walk = |start: &str, consuming_only: bool| {
        let mut seen = BTreeSet::new();
        let mut queue = vec![start.to_string()];
        while let Some(id) = queue.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(job) = config.jobs.get(&id) {
                // On CircleCI, an approval in `after` stays while its job runs (the plan keeps
                // it). Other providers have no approval jobs: a `circleci:` block means nothing.
                queue.extend(
                    job.needs
                        .iter()
                        .filter(|need| {
                            !consuming_only
                                || (!job.after.contains(*need)
                                    && !(id == dependent_id && order_only.contains(&need.as_str())))
                                || (provider == "circleci"
                                    && config
                                        .jobs
                                        .get(*need)
                                        .is_some_and(crate::skip_flow::is_approval))
                        })
                        .cloned(),
                );
            }
        }
        seen
    };
    let runs_with_dependent = walk(dependent_id, true);
    let mut producers = vec![(after_id.to_string(), format!("`{after_id}`"))];
    for id in walk(after_id, false) {
        if id != after_id && !runs_with_dependent.contains(&id) && config.jobs.contains_key(&id) {
            producers.push((id.clone(), format!("`{id}`, upstream of `{after_id}`,")));
        }
    }
    producers
}
