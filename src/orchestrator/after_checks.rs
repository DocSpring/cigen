//! The refusals that keep `after` honest. A job in another job's `after` may skip while that job
//! runs, so the dependent must consume nothing from it. Each check reads the expanded config one
//! instance at a time, with the modules' steps in place, and refuses an edge it can see
//! consumption across: a `needs.<job>` read (outputs, results), an artifact download against an
//! upload, a cache restore that could find what the job saved, cigen's own install job, and on
//! CircleCI a workspace attach against a persist upstream. Consumption cigen can't see (a
//! reusable workflow's own steps, an action's internal cache) is documented; it fails the
//! dependent's run rather than passing it, since `after` jobs stay in the hash.

mod keys;
mod producers;
mod reasons;
mod restores;
mod scan;

use anyhow::Result;
use std::collections::BTreeMap;

use crate::config::{ConfigError, ConfigErrors, ErrorCode};
use crate::schema::{CigenConfig, Job};
use producers::producers;
use reasons::{job_value, reasons};
pub use restores::restored_needs;
use scan::Uses;

/// Refuses every `after` edge in the expanded `config` (one job per instance, modules expanded
/// for `provider`) across which the dependent consumes something, and on GitHub Actions a
/// `gate_name` a job may report a check under (`config::gate_name::collisions`).
pub fn check(config: &CigenConfig, provider: &str) -> Result<()> {
    let mut errors = BTreeMap::new();
    let skip_flows = crate::skip_flow::SkipFlows::new(config);
    for (dependent_id, dependent) in &config.jobs {
        if dependent.after.is_empty() {
            continue;
        }
        let used = Uses::of(dependent, provider);
        for after_id in &dependent.after {
            let Some(after) = config.jobs.get(after_id) else {
                continue;
            };
            let producers = producers(config, provider, dependent_id, after_id, &[after_id]);
            // An `after` job that never skips on a pass is left out only with its approvals, when
            // the pipeline leaves them out (`triggers:`, `changed_from_main`), and when it runs the
            // dependent waits for it and so for them (#839).
            let can_skip = skip_flows.of(after_id, provider).is_ok();
            if provider == "circleci" && can_skip {
                for (approval, label) in producers.iter().skip(1) {
                    if crate::skip_flow::is_approval(&config.jobs[approval]) {
                        let error = approval_error(
                            dependent_id,
                            dependent,
                            after_id,
                            after,
                            approval,
                            label,
                        );
                        errors.entry(error.to_string()).or_insert(error);
                    }
                }
            }
            for reason in reasons(config, provider, &used, &producers, after_id, after) {
                let message = format!(
                    "job `{dependent_id}` has `{after_id}` in its `after`{}, but {reason}",
                    added_by_after_all(dependent, after_id)
                );
                let suggestion = if dependent.after_all_added.iter().any(|id| id == after_id) {
                    after_all_suggestion(dependent_id, after_id, after)
                } else {
                    format!(
                        "Move `{after_config_id}` from `after` to `needs`: `{dependent_id}` uses \
                         what it produces, so `{after_config_id}` can't skip while `{dependent_id}` runs.",
                        after_config_id = config_id(after_id, after)
                    )
                };
                let error = ConfigError::new(ErrorCode::AfterConsumed, message.clone())
                    .at(&[
                        "workflows",
                        dependent.workflow.as_deref().unwrap_or_default(),
                        "jobs",
                        config_id(dependent_id, dependent),
                        "after",
                    ])
                    .suggest(suggestion);
                errors.entry(message).or_insert(error);
            }
        }
    }
    // A gate name another check could report under, by the ids jobs are generated as (#577).
    if provider == "github" {
        for error in crate::config::gate_name::collisions(config) {
            errors.entry(error.to_string()).or_insert(error);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ConfigErrors(errors.into_values().collect()).into())
    }
}

/// What `dependent_id` consumes from `need_id` in the expanded `config` for `provider`: the
/// reasons [`check`] would refuse `need_id` in its `after`, none when it could be there (a job
/// it can't find counts as consumed). With
/// `every_need_read`, a read of every need (`toJSON(needs)`, `needs.*`) counts; without it, only
/// what names this need does, so a required gate that checks every need's result shows as one.
pub fn consumption(
    config: &CigenConfig,
    provider: &str,
    dependent_id: &str,
    need_id: &str,
    every_need_read: bool,
) -> Vec<String> {
    let (Some(dependent), Some(need)) = (config.jobs.get(dependent_id), config.jobs.get(need_id))
    else {
        // Unseen, so it may use anything: never advise `after` over it.
        return vec![format!(
            "cigen can't find `{dependent_id}` or `{need_id}` to read"
        )];
    };
    let mut used = Uses::of(dependent, provider);
    if !every_need_read {
        used.needs_reads.retain(|read| !read.reads_every_need());
    }
    let producers = producers(config, provider, dependent_id, need_id, &[need_id]);
    reasons(config, provider, &used, &producers, need_id, need)
}

/// Whether `job`'s own steps restore a cache or attach a workspace, or a project command they call
/// does, at any depth (#1097). cigen can't tell all such a step reads, so it may take what a need
/// made. `config` is read before modules expand, so a module's steps don't count.
pub fn restores_own(config: &CigenConfig, job: &Job, provider: &str) -> bool {
    let restores = |uses: Uses| {
        uses.attaches_workspace
            || (uses.caches.iter())
                .any(|cache| !cache.exact.is_empty() || !cache.prefixes.is_empty())
    };
    if restores(Uses::of(job, provider)) {
        return true;
    }
    // A job whose commands can't be listed may call any of them.
    let Ok(called) = crate::inputs::commands::commands_used(config, job) else {
        return true;
    };
    (called.iter())
        .filter_map(|name| config.commands.get(name))
        .any(|command| restores(Uses::of_steps(&command.steps)))
}

/// The refusals for each provider `config` generates for, as `cigen validate` reports them (and
/// [`super::command_env`]'s): the
/// config expanded the way generation expands it. A config that doesn't expand reports nothing
/// here; generation reports why.
pub fn check_providers(config: &CigenConfig, project_root: &std::path::Path) -> Vec<ConfigError> {
    let mut errors = BTreeMap::new();
    let mut expanded = config.clone();
    if super::expand_instances(&mut expanded).is_err() {
        return Vec::new();
    }
    for provider in &config.providers {
        let mut provider_config = expanded.clone();
        if crate::modules::expand_jobs(&mut provider_config, provider, project_root).is_err() {
            continue;
        }
        if let Err(error) = check(&provider_config, provider)
            && let Some(found) = error.downcast_ref::<ConfigErrors>()
        {
            for error in found.iter() {
                errors
                    .entry(error.to_string())
                    .or_insert_with(|| error.clone());
            }
        }
        // A named command input on a job that always runs (`super::command_env`).
        for error in super::command_env::errors(&provider_config, provider) {
            errors.entry(error.to_string()).or_insert(error);
        }
    }
    errors.into_values().collect()
}

/// An approval upstream of the `after` job that the dependent doesn't need itself: when the
/// dependent runs and the `after` job skips, CircleCI's plan leaves the approval out with it, and
/// the dependent would run unapproved.
fn approval_error(
    dependent_id: &str,
    dependent: &Job,
    after_id: &str,
    after: &Job,
    approval: &str,
    label: &str,
) -> ConfigError {
    let after_config_id = config_id(after_id, after);
    ConfigError::new(
        ErrorCode::AfterApproval,
        format!(
            "job `{dependent_id}` has `{after_id}` in its `after`{}, but {label} is an approval: \
             when `{after_id}` skips it's left out too, and `{dependent_id}` would run unapproved",
            added_by_after_all(dependent, after_id)
        ),
    )
    .at(&[
        "workflows",
        dependent.workflow.as_deref().unwrap_or_default(),
        "jobs",
        config_id(dependent_id, dependent),
        "after",
    ])
    .suggest(if dependent.after_all_added.iter().any(|id| id == after_id) {
        after_all_suggestion(dependent_id, after_id, after)
    } else {
        format!(
            "Move `{after_config_id}` from `after` to `needs`, or add `{approval}` to `{dependent_id}`'s \
             `needs` so the approval holds it back directly."
        )
    })
}

/// " (added by `after_all`)" when `after_all` put `after_id` in the dependent's `after`, which
/// the user never wrote.
fn added_by_after_all(dependent: &Job, after_id: &str) -> &'static str {
    if dependent.after_all_added.iter().any(|id| id == after_id) {
        " (added by `after_all`)"
    } else {
        ""
    }
}

/// The fix for an entry `after_all` added: leave the job out of the wait, or wait for it fully.
fn after_all_suggestion(dependent_id: &str, after_id: &str, after: &Job) -> String {
    let after_config_id = config_id(after_id, after);
    format!(
        "`{dependent_id}` sets `after_all`, which added `{after_config_id}`. Set `gates: false` on \
         `{after_config_id}` to leave it out of every `after_all` wait, or `after_all: true` to make \
         it wait for the others too; or add `{after_config_id}` to `{dependent_id}`'s `needs`."
    )
}

fn config_id<'a>(instance_id: &'a str, job: &'a Job) -> &'a str {
    job.config_id.as_deref().unwrap_or(instance_id)
}

#[cfg(test)]
mod stand_in_tests;
#[cfg(test)]
mod tests;
