//! Why a dependent consumes from a job in its `after`: the reasons [`super::check`] refuses the
//! edge for, one per kind of consumption.

use super::config_id;
use super::keys;
use super::scan::{self, CacheUse, Uses};
use crate::schema::{CigenConfig, CigenInstall, Job};
use serde_yaml::Value;

/// Why the dependent (`used`) consumes from `after`, one reason per kind of consumption.
pub(super) fn reasons(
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
        let (own, stand_in) = Uses::of_job_and_stand_in(producer, provider);
        let saves: Vec<(&str, bool)> = (own.caches.iter().map(|cache| (cache, false)))
            .chain(stand_in.caches.iter().map(|cache| (cache, true)))
            .flat_map(|(cache, stand_in)| {
                cache
                    .saves
                    .iter()
                    .map(move |save| (save.as_str(), stand_in))
            })
            .collect();
        let only_its_stand_in = |key: &str| {
            provider == "circleci" && only_stand_in_saves(config, provider, producer_id, key)
        };
        if let Some(reason) = cache_reason(&used.caches, &saves, label, only_its_stand_in) {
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

/// The value CircleCI sets anew for every run of a workflow, a rerun included. A pipeline's id
/// and number stay the same when a workflow is rerun, so a key with them could find what an
/// earlier attempt saved.
const WORKFLOW_ID: &str = ".Environment.CIRCLE_WORKFLOW_ID";

/// Whether the cache `key` a dependent restores can only find what `producer_id`'s `when_skipped`
/// stand-in saved in this run of the workflow (#908). The key ends on the workflow's id, so a
/// key from another run can't match it, even by CircleCI's prefix lookup. And every save in the
/// config that could match it is the stand-in's: never the job's own steps or another job's. The
/// stand-in runs exactly when the job skips, so the dependent finds the stand-in's cache when the
/// job skipped and nothing when it ran.
fn only_stand_in_saves(config: &CigenConfig, provider: &str, producer_id: &str, key: &str) -> bool {
    if !keys::ends_on(key, WORKFLOW_ID) {
        return false;
    }
    config.jobs.iter().all(|(id, job)| {
        let (own, stand_in) = Uses::of_job_and_stand_in(job, provider);
        let matches = |uses: &Uses| {
            (uses.caches.iter())
                .flat_map(|cache| &cache.saves)
                .any(|save| keys::could_match(key, save, true))
        };
        !matches(&own) && (id == producer_id || !matches(&stand_in))
    })
}

/// Why a restore in `restores` could find a save in `saves` (each with whether the stand-in
/// makes it), unless the save is the stand-in's and `only_its_stand_in` holds for the key.
fn cache_reason(
    restores: &[CacheUse],
    saves: &[(&str, bool)],
    label: &str,
    only_its_stand_in: impl Fn(&str) -> bool,
) -> Option<String> {
    if saves.is_empty() {
        return None;
    }
    for restore in restores {
        if restore.depends_on_hit {
            return Some(format!(
                "a cache restore fails on a miss or reads `cache-hit`, and {label} saves caches"
            ));
        }
        for &(save, stand_in) in saves {
            if let Some(key) = restore.exact.iter().find(|key| {
                keys::could_match(key, save, restore.prefix_only)
                    && !(stand_in && only_its_stand_in(key))
            }) {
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

/// The part of a job a provider generates from: everything but the other provider's block.
pub(super) fn job_value(job: &Job, provider: &str) -> Value {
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
