//! The planner's closure in replay: under `skip: planner` a job that runs runs every job it
//! needs, except those in its `after`.

use super::model::Outcome;
use super::runs;
use crate::schema::CigenConfig;
use std::collections::{BTreeMap, BTreeSet};

/// One job instance's outcome at a commit, before the planner's closure.
pub(super) struct Pending {
    pub name: String,
    pub outcome: Result<Outcome, String>,
    pub entries: runs::Entries,
    pub image_tags: bool,
    /// Its workflow plans before any job starts (`skip: planner`)
    pub planner: bool,
}

pub(super) fn planner(config: &CigenConfig, workflow: &str) -> bool {
    config
        .workflows
        .get(workflow)
        .is_some_and(|w| w.skip_mode() == crate::schema::SkipMode::Planner)
}

/// What the planner's closure changed at one commit.
#[derive(Default)]
pub(super) struct Closure {
    /// Jobs that passed but ran, because these jobs that need them ran
    pub ran_for: BTreeMap<String, BTreeSet<String>>,
    /// Jobs that skipped while these jobs, which have them in their `after`, ran
    pub skipped_while: BTreeMap<String, BTreeSet<String>>,
}

/// Under the planner a skipped job gets no runner, so a job that runs runs every job it needs
/// (the `--github-decide` closure), except those in its `after`, from which it consumes nothing.
/// Turns those passes into runs.
pub(super) fn planner_closure(config: &CigenConfig, pending: &mut [Pending]) -> Closure {
    let mut closure = Closure::default();
    if !pending.iter().any(|job| job.planner) {
        return closure;
    }
    // A config whose graph doesn't build has failed hashing already: leave it as it is.
    let Ok(dag) = crate::orchestrator::JobDAG::build(config) else {
        return closure;
    };
    let edges: BTreeMap<&str, (&[String], &[String])> = dag
        .jobs()
        .iter()
        .map(|(id, job)| {
            (
                id.as_str(),
                (job.job.needs.as_slice(), job.job.after.as_slice()),
            )
        })
        .collect();
    let index: BTreeMap<String, usize> = pending
        .iter()
        .enumerate()
        .map(|(i, job)| (job.name.clone(), i))
        .collect();
    let runs = |job: &Pending| !matches!(job.outcome, Ok(Outcome::Skipped));
    let mut queue: Vec<usize> = (0..pending.len())
        .filter(|i| pending[*i].planner && runs(&pending[*i]))
        .collect();
    while let Some(i) = queue.pop() {
        let dependent = pending[i].name.clone();
        let Some((needs, after)) = edges.get(dependent.as_str()) else {
            continue;
        };
        for need in needs.iter() {
            // Needs stay within a workflow, so every job here is under the planner too.
            let Some(&j) = index.get(need) else { continue };
            if runs(&pending[j]) {
                continue;
            }
            if after.contains(need) {
                closure
                    .skipped_while
                    .entry(need.clone())
                    .or_default()
                    .insert(dependent.clone());
                continue;
            }
            pending[j].outcome = Ok(Outcome::Ran);
            closure
                .ran_for
                .entry(need.clone())
                .or_default()
                .insert(dependent.clone());
            queue.push(j);
        }
    }
    // A job forced later may have been recorded as skipping beside a job it now runs for.
    for job in closure.ran_for.keys() {
        closure.skipped_while.remove(job);
    }
    closure
}
