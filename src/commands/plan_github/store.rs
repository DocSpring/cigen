//! `--github-decide --store-url`: the planner looks every planned job's hash up in a pass-record
//! store itself (HTTP, or an S3 bucket), in one batched lookup under an overall deadline, instead of reading
//! the cache lookups' `--hit`s. Whatever goes wrong (no token and no repository id, the store
//! down, slow, wrong or refusing) prints a warning and every job is a miss, so every job runs.

use super::super::store_env::{S3Args, key, run_identity, store};
use cigen::store::{LOOKUP_DEADLINE, PassKey};
use std::collections::BTreeMap;

/// `cache-hit`-style results for each `(name, hash)`: `true` for a pass the run may trust,
/// `false` for none, and empty when the lookup failed or the hash can't have a pass.
pub(crate) fn store_hits(
    url: &str,
    s3: &S3Args,
    generation: u32,
    hashes: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let keys: BTreeMap<String, PassKey> = hashes
        .iter()
        .filter_map(|(name, hash)| {
            key(generation, name, hash)
                .ok()
                .map(|key| (name.clone(), key))
        })
        .collect();
    let misses = || {
        hashes
            .keys()
            .map(|name| (name.clone(), String::new()))
            .collect()
    };
    // The token request (for the HTTP store) and the lookup share one deadline.
    let store = match store(url, s3, LOOKUP_DEADLINE) {
        Ok(Some(store)) => store,
        Ok(None) => {
            println!(
                "::warning title=cigen plan::no credentials for the store (no OIDC token or repository id, or no bucket keys: a fork's pull request gets none), so the store wasn't asked and every job runs"
            );
            return misses();
        }
        Err(error) => {
            println!("::warning title=cigen plan::every job runs: {error:#}");
            return misses();
        }
    };
    let asked: Vec<PassKey> = keys.values().cloned().collect();
    let found = match store.lookup(&run_identity(), &asked) {
        Ok(found) => found,
        Err(error) => {
            println!(
                "::warning title=cigen plan::the store's lookup failed, so every job runs: {error:#}"
            );
            return misses();
        }
    };
    hashes
        .keys()
        .map(|name| {
            let hit = keys.get(name).is_some_and(|key| found.contains_key(key));
            (
                name.clone(),
                if hit { "true".into() } else { String::new() },
            )
        })
        .collect()
}
