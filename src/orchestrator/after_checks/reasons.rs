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
