//! The commit whose pass a stand-in's skipped job reuses (#642), handed to the stand-in as
//! `passed_sha_<job>`, which it reads as `CIGEN_SKIPPED_PASSED_SHA`. Known only from:
//!
//! - a pass store: the commit its record names (`PassRecord::sha`);
//! - the Actions cache: the commit the pass marker names, on its second line, which the plan job
//!   restores for a stand-in's job only (`lookup.rs`), after the lookup-only restore that decides;
//! - a merge group's pass of this commit (`queue.rs`): this commit.
//!
//! Anything else is unknown, and an unknown commit is empty, never a guess: a marker from before
//! #642 (the date alone), a job that saves its own record, a restore that failed. None of it
//! changes a decision: it's read after the plan is made, and only for jobs that skip.

use super::decide::{Decision, Lookups};
use std::collections::BTreeMap;
use std::path::Path;

/// `passed_sha_<job>` for each job in `stand_ins` that the plan skips, where the commit is known.
pub(super) fn outputs(
    plan: &BTreeMap<String, Decision>,
    lookups: &Lookups,
    stand_ins: &[String],
    home: Option<&Path>,
    this_commit: &str,
) -> Vec<(String, String)> {
    plan.iter()
        .filter(|(job, decision)| decision.skip && stand_ins.contains(job))
        .filter_map(|(job, _)| {
            passed_sha(job, lookups, home, this_commit)
                .map(|sha| (format!("passed_sha_{job}"), sha))
        })
        .collect()
}

fn passed_sha(
    job: &str,
    lookups: &Lookups,
    home: Option<&Path>,
    this_commit: &str,
) -> Option<String> {
    let found = if let Some(sha) = lookups.store_commits.get(job) {
        Some(sha.clone())
    } else if lookups.planned.get(job).map(String::as_str) == Some("true") {
        home.and_then(|home| marker_commit(home, job, lookups.hashes.get(job)?))
    } else {
        None
    };
    let found = found.and_then(|sha| commit(&sha));
    // The plan skipped it on the merge group's pass of this commit alone.
    found.or_else(|| {
        lookups
            .queued
            .contains_key(job)
            .then(|| commit(this_commit))
            .flatten()
    })
}

/// The commit on the second line of job `job`'s marker for `hash`, as the gate wrote it
/// (`record_lines` in the GitHub provider), under `home`.
pub(super) fn marker_commit(home: &Path, job: &str, hash: &str) -> Option<String> {
    // The hash names the file: anything but a digest could climb out of the directory.
    let digest = hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !digest || job.contains(['/', '\\']) || job.starts_with('.') {
        return None;
    }
    let path = home.join(".cache/cigen/skip-cache").join(job).join(hash);
    let text = std::fs::read_to_string(path).ok()?;
    commit(text.lines().nth(1)?)
}

/// `value` when it's a commit id (40 or 64 lowercase hex digits), with no surrounding space.
pub(super) fn commit(value: &str) -> Option<String> {
    let value = value.trim();
    let hex = value
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    (hex && matches!(value.len(), 40 | 64)).then(|| value.to_string())
}

#[cfg(test)]
#[path = "passed_tests.rs"]
mod tests;
