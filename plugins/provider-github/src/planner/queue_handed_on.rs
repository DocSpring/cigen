//! Which jobs a merge group hands on to `main` (`queue.rs`): only those that read nothing of the
//! `github` context but what every event shares, nor their workflow nor any job they need.

use super::super::Planning;
use crate::context::Context;
use cigen::github_events::{reads_only_what_every_event_shares, without_cache_save_tests};
use cigen::plugin::protocol::step::StepType;
use cigen::plugin::protocol::{JobDefinition, Step};
use std::collections::{BTreeMap, BTreeSet};

/// The jobs whose passes a merge group hands on: those the gate records itself, that read only
/// what every event shares, as do their workflow's `env` and `defaults` and every job they need,
/// however far back ([`shares_every_event`]). Any other job may have skipped work in the merge
/// group that it does on `main` (a step only on `push`, a deploy on `main`, a need's output that
/// says which), so it isn't handed on and runs there.
pub(super) fn handed_on<'a>(planning: &'a Planning, context: &Context) -> Vec<&'a str> {
    if !reads_only_what_every_event_shares(&context.workflow_env_text) {
        return Vec::new();
    }
    planning
        .planned
        .keys()
        .copied()
        .filter(|name| {
            planning.records(name)
                && !planning.saves_own_record(name)
                && shares_every_event(planning, name, &mut BTreeSet::new())
        })
        .collect()
}

/// Whether job `name` and every job it needs, however far back, read only what every event
/// shares: their config's values (steps, `env`, `if:` and the rest, modules' steps included), not
/// cigen's own steps. A need cigen doesn't know fails closed.
fn shares_every_event<'a>(
    planning: &'a Planning,
    name: &'a str,
    seen: &mut BTreeSet<&'a str>,
) -> bool {
    if !seen.insert(name) {
        return true;
    }
    let Some(job) = planning.jobs.iter().find(|job| job.id == name) else {
        return false;
    };
    let values = |map: &BTreeMap<String, String>| map.values().cloned().collect::<Vec<_>>();
    let text = format!(
        "{:?} {:?} {:?} {:?} {:?} {:?}",
        steps_as_read(job),
        values(&job.env),
        extra_as_read(job),
        values(&job.checkout),
        job.matrix,
        job.matrix_rows
    );
    reads_only_what_every_event_shares(&text)
        && job
            .needs
            .iter()
            .all(|need| shares_every_event(planning, need, seen))
}

/// Job `job`'s steps as [`shares_every_event`] reads them: a step its modules added that saves a
/// dependency cache has its condition's tests of the branch and the event taken out
/// (`without_cache_save_tests`), as they only decide whether that cache is saved. When `main`
/// skips the job, its cache isn't refreshed that time; the next run on `main` refreshes it.
fn steps_as_read(job: &JobDefinition) -> Vec<Step> {
    let mut steps = job.steps.clone();
    for index in &job.module_steps {
        let Some(Step {
            step_type: Some(StepType::Uses(uses)),
        }) = usize::try_from(*index)
            .ok()
            .and_then(|index| steps.get_mut(index))
        else {
            continue;
        };
        if uses.module.starts_with("actions/cache/save@") {
            uses.r#if = without_cache_save_tests(&uses.r#if);
        }
        for (key, value) in &mut uses.with {
            if key == "save-if" || key == "save-cache" {
                *value = without_cache_save_tests(value);
            }
        }
    }
    steps
}

/// Job `job`'s GitHub keys as [`shares_every_event`] reads them: one its modules set (kache's
/// write `environment`, named only on a push to the save branch) without its tests of the branch
/// and the event, as it only decides whether a cache is written; the job's own as they are.
fn extra_as_read(job: &JobDefinition) -> Vec<String> {
    job.extra
        .iter()
        .map(|(key, value)| {
            if job.module_job_keys.contains(key) {
                without_cache_save_tests(value)
            } else {
                value.clone()
            }
        })
        .collect()
}
