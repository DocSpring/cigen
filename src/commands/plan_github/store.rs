//! `--github-decide --store-url`: the planner looks every planned job's hash up in a pass-record
//! store itself (HTTP, or an S3 bucket), in one batched lookup under an overall deadline, instead of reading
//! the cache lookups' `--hit`s. Whatever goes wrong (no token and no repository id, the store
//! down, slow, wrong or refusing) prints a warning and every job is a miss, so every job runs.

use super::super::store_env::{S3Args, key, run_identity, store};
use cigen::store::{LOOKUP_DEADLINE, PassKey};
use std::collections::BTreeMap;

/// `cache-hit`-style results for each `(name, hash)`: `true` for a pass the run may trust,
/// and empty for none, or when the lookup failed or the hash can't have a pass.
pub(crate) fn store_hits(
    url: &str,
    s3: &S3Args,
    generation: u32,
    hashes: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    store_passes(url, s3, generation, hashes)
        .into_iter()
        .map(|(name, pass)| {
            (
                name,
                if pass.is_some() {
                    "true".into()
                } else {
                    String::new()
                },
            )
        })
        .collect()
}

/// Each `(name, hash)`'s pass the run may trust, as the commit the store says it was recorded
/// for (`PassRecord::sha`, which may be empty), or `None` for no pass, or when the lookup failed
/// or the hash can't have a pass.
pub(crate) fn store_passes(
    url: &str,
    s3: &S3Args,
    generation: u32,
    hashes: &BTreeMap<String, String>,
) -> BTreeMap<String, Option<String>> {
    let keys: BTreeMap<String, PassKey> = hashes
        .iter()
        .filter_map(|(name, hash)| {
            key(generation, name, hash)
                .ok()
                .map(|key| (name.clone(), key))
        })
        .collect();
    let misses = || hashes.keys().map(|name| (name.clone(), None)).collect();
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
            let pass = keys.get(name).and_then(|key| found.get(key));
            (name.clone(), pass.map(|record| record.sha.clone()))
        })
        .collect()
}
