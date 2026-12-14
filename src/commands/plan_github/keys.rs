//! The short keys a planned job's outputs go under. A split matrix's job ids run to 70
//! characters, and the workflow names each output several times per job, so the provider gives
//! each planned job a key (`--github-job <name>#<key>:...`), its place in the plan, and reads
//! `hash_<key>`, `plan_<key>` and the rest. A job given without one keeps its name.

use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// The outputs named after one job, `<prefix>_<job>`.
const PREFIXES: &[&str] = &[
    "hash",
    "plan",
    "queued",
    "passed_sha",
    "node_releases",
    "rust_channels",
    "action_refs",
    "command_outputs",
];

/// `<name>#<key>` split into the name and its key, or the name alone.
pub(super) fn split(named: &str) -> Result<(&str, Option<&str>)> {
    match named.split_once('#') {
        None => Ok((named, None)),
        // A key is the provider's number: never empty, never another job's id.
        Some((name, key))
            if !name.is_empty() && !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()) =>
        {
            Ok((name, Some(key)))
        }
        Some(_) => bail!("`{named}` should be `<name>#<key>`, with a number as the key"),
    }
}

/// Each job-named output's name under its job's key, for the jobs given one.
pub(super) struct Keys(BTreeMap<String, String>);

impl Keys {
    /// The keys `jobs` (`--github-job` values) give. Two jobs under one key are refused: each would
    /// read the other's plan.
    pub(super) fn of(jobs: &[String]) -> Result<Self> {
        let mut names = BTreeMap::new();
        let mut owners: BTreeMap<String, String> = BTreeMap::new();
        for job in jobs {
            let named = job.split(':').next().unwrap_or(job);
            let named = named.split(['=', '@']).next().unwrap_or(named);
            let (name, Some(key)) = split(named)? else {
                continue;
            };
            if let Some(other) = owners.insert(key.to_string(), name.to_string())
                && other != name
            {
                bail!("`--github-job` gives `{other}` and `{name}` the same key `{key}`");
            }
            for prefix in PREFIXES {
                names.insert(format!("{prefix}_{name}"), format!("{prefix}_{key}"));
            }
        }
        Ok(Self(names))
    }

    /// `outputs` with each job-named output under its job's key.
    pub(super) fn apply(&self, outputs: Vec<(String, String)>) -> Vec<(String, String)> {
        outputs
            .into_iter()
            .map(|(name, value)| match self.0.get(&name) {
                Some(keyed) => (keyed.clone(), value),
                None => (name, value),
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
