//! The refusals that keep `after` honest. A job in another job's `after` may skip while that job
//! runs, so the dependent must consume nothing from it. Each check reads the expanded config one
//! instance at a time, with the modules' steps in place, and refuses an edge it can see
//! consumption across: a `needs.<job>` read (outputs, results), an artifact download against an
//! upload, a cache restore that could find what the job saved, cigen's own install job, and on
//! CircleCI a workspace attach against a persist upstream. Consumption cigen can't see (a
//! reusable workflow's own steps, an action's internal cache) is documented; it fails the
//! dependent's run rather than passing it, since `after` jobs stay in the hash.

mod keys;
mod restores;
mod scan;

use anyhow::Result;
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};

use crate::config::{ConfigError, ConfigErrors, ErrorCode};
use crate::schema::{CigenConfig, CigenInstall, Job};
pub use restores::restored_needs;
use scan::{CacheUse, Uses};

/// Refuses every `after` edge in the expanded `config` (one job per instance, modules expanded
/// for `provider`) across which the dependent consumes something.
pub fn check(config: &CigenConfig, provider: &str) -> Result<()> {
    let mut errors = BTreeMap::new();
    for (dependent_id, dependent) in &config.jobs {
        if dependent.after.is_empty() {
            continue;
        }
        let used = Uses::of(dependent, provider);
        for after_id in &dependent.after {
            let Some(after) = config.jobs.get(after_id) else {
                continue;
            };
            let producers = producers(config, provider, dependent_id, after_id);
            if provider == "circleci" {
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
                let message =
                    format!("job `{dependent_id}` has `{after_id}` in its `after`, but {reason}");
                let error = ConfigError::new(ErrorCode::AfterConsumed, message.clone())
                    .at(&[
                        "workflows",
                        dependent.workflow.as_deref().unwrap_or_default(),
                        "jobs",
                        config_id(dependent_id, dependent),
                        "after",
                    ])
                    .suggest(format!(
                        "Move `{after_config_id}` from `after` to `needs`: `{dependent_id}` uses \
                         what it produces, so `{after_config_id}` can't skip while `{dependent_id}` runs.",
                        after_config_id = config_id(after_id, after)
                    ));
                errors.entry(message).or_insert(error);
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ConfigErrors(errors.into_values().collect()).into())
    }
}

/// The refusals for each provider `config` generates for, as `cigen validate` reports them: the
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
            "job `{dependent_id}` has `{after_id}` in its `after`, but {label} is an approval: \
             when `{after_id}` skips it's left out too, and `{dependent_id}` would run unapproved"
        ),
    )
    .at(&[
        "workflows",
        dependent.workflow.as_deref().unwrap_or_default(),
        "jobs",
        config_id(dependent_id, dependent),
        "after",
    ])
    .suggest(format!(
        "Move `{after_config_id}` from `after` to `needs`, or add `{approval}` to `{dependent_id}`'s \
         `needs` so the approval holds it back directly."
    ))
}

fn config_id<'a>(instance_id: &'a str, job: &'a Job) -> &'a str {
    job.config_id.as_deref().unwrap_or(instance_id)
}

/// Why the dependent (`used`) consumes from `after`, one reason per kind of consumption.
fn reasons(
    config: &CigenConfig,
    provider: &str,
    used: &Uses,
    producers: &[(String, String)],
    after_id: &str,
    after: &Job,
) -> Vec<String> {
    let mut reasons = Vec::new();
    let names = [after_id, config_id(after_id, after)];
    if let Some(read) = used.needs_reads.iter().find(|read| read.reads_any(&names)) {
        reasons.push(format!("reads `{}` from it", read.text));
    }

    // What could be missing when the dependent runs and `after` skips: its uploads and saves,
    // and those of every job upstream of it that only it kept running.
    for (producer_id, label) in producers {
        let producer = &config.jobs[producer_id];
        let produced = Uses::of(producer, provider);
        if let Some(download) = used.downloads.iter().find(|download| {
            produced
                .uploads
                .iter()
                .any(|upload| scan::same_artifact(&download.name, upload))
                || !producer.artifacts.is_empty()
        }) {
            reasons.push(format!(
                "downloads {} and {label} uploads artifacts",
                download.describe()
            ));
        }
        if let Some(reason) = cache_reason(&used.caches, &produced.caches, label) {
            reasons.push(reason);
        }
    }

    if let CigenInstall::Job(install) = &config.cigen_install
        && names.contains(&install.as_str())
    {
        reasons.push(
            "it's the `cigen_install` job, whose `cigen-bin` artifact every skip step downloads"
                .to_string(),
        );
    }

    // The workspace a job attaches holds what every job upstream of it persisted, so a persist
    // by one that skips with `after` is missing.
    if provider == "circleci"
        && used.attaches_workspace
        && let Some((persister, _)) = producers
            .iter()
            .find(|(id, _)| Uses::of(&config.jobs[id], provider).persists_workspace)
    {
        let upstream = if persister == after_id {
            String::new()
        } else {
            format!(" upstream of `{after_id}`")
        };
        reasons.push(format!(
            "attaches the workspace, which `{persister}` persists to{upstream}"
        ));
    }
    reasons
}

fn cache_reason(restores: &[CacheUse], saves: &[CacheUse], label: &str) -> Option<String> {
    let saved: Vec<&str> = saves
        .iter()
        .flat_map(|cache| cache.saves.iter().map(String::as_str))
        .collect();
    if saved.is_empty() {
        return None;
    }
    for restore in restores {
        if restore.depends_on_hit {
            return Some(format!(
                "a cache restore fails on a miss or reads `cache-hit`, and {label} saves caches"
            ));
        }
        for save in &saved {
            if let Some(key) = restore
                .exact
                .iter()
                .find(|key| keys::could_match(key, save, restore.prefix_only))
            {
                return Some(format!(
                    "restores cache key `{key}`, which could find the key `{save}` that {label} saves"
                ));
            }
            if let Some(key) = restore
                .prefixes
                .iter()
                .find(|key| keys::could_match(key, save, true))
            {
                return Some(format!(
                    "restores cache key prefix `{key}`, which could find the key `{save}` that {label} saves"
                ));
            }
        }
    }
    None
}

/// The jobs whose uploads, saves, persists and approvals may be missing when `dependent_id` runs and `after_id`
/// skips, each with how to name it: `after_id` itself, and every job it needs, directly or not,
/// that the dependent doesn't make run through a consuming need of its own (or, on CircleCI, an
/// approval in an `after`, which stays while its job runs). The edge from `dependent_id` to
/// `after_id` never counts as consuming, so a need that skips while its outputs are restored
/// (`restores.rs`) is read as an `after` job is.
fn producers(
    config: &CigenConfig,
    provider: &str,
    dependent_id: &str,
    after_id: &str,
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
                                    && !(id == dependent_id && need.as_str() == after_id))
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

/// The part of a job a provider generates from: everything but the other provider's block.
fn job_value(job: &Job, provider: &str) -> Value {
    let mut value = serde_yaml::to_value(job).unwrap_or(Value::Null);
    if let Value::Mapping(map) = &mut value {
        for other in ["github", "circleci"]
            .into_iter()
            .filter(|p| *p != provider)
        {
            map.remove(other);
        }
        // Its own `needs` and `after` name jobs; they aren't reads.
        map.remove("needs");
        map.remove("after");
    }
    value
}

#[cfg(test)]
mod tests;
