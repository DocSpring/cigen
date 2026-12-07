//! Looking up an action ref by its key (`owner/repo@ref`), with the same requests, limits and
//! stand-in file as hashing: what it points to now, and whether a plan's refs have moved.

use super::{cached, is_commit};
use std::collections::BTreeMap;

/// The commit an action ref (`owner/repo@ref`) points to now, as hashing would resolve it (the
/// same requests, limits and stand-in file): `cigen analyze --fix` pins `uses:` with it.
pub fn commit_now(key: &str) -> Result<String, String> {
    let Some((repository, reference)) = key.rsplit_once('@') else {
        return Err(format!("`{key}` isn't `owner/repo@ref`"));
    };
    if is_commit(reference) {
        return Ok(reference.to_string());
    }
    cached(key, repository, reference)
}

/// Checks, after the runner downloaded the job's actions, that each ref its plan handed it
/// (`owner/repo@ref` → commit) still points to the plan's commit, asking the server again. A
/// message for each that moved or can't be checked: the job may have run other code than its
/// hash covers, so it mustn't record a pass.
pub fn moved_since_plan(planned: &BTreeMap<String, String>) -> Vec<String> {
    planned
        .iter()
        .filter_map(|(key, commit)| {
            let looked_up = match key.rsplit_once('@') {
                Some((repository, reference)) => cached(key, repository, reference),
                None => Err("it isn't `owner/repo@ref`".to_string()),
            };
            match looked_up {
                Ok(now) if now.eq_ignore_ascii_case(commit) => None,
                Ok(now) => Some(format!(
                    "action `{key}` moved from {commit}, the commit its plan hashed, to {now}, which the job may have run"
                )),
                Err(error) => Some(format!(
                    "can't check that action `{key}` still points to {commit}, the commit its plan hashed ({error})"
                )),
            }
        })
        .collect()
}
