//! The restored edges in the planned config (`cigen::outputs::circleci`). For each job that
//! stays and restores the outputs of a need the plan skips, it writes the checksum of the need's
//! hash into the job's restore keys and marks the unpack as skipped, so the unpack reads the
//! cache entry and names the hash when the entry is gone. Every restore left unfilled is
//! dropped, and so is the workspace attach of a job that takes no outputs from a job that runs.
//!
//! It fails rather than continue with a job that would run without its need's outputs: a
//! skipped need with no hash, or a job with no restore or unpack step for it. The plan then
//! falls back to running every job.

use super::Edges;
use anyhow::{Result, bail};
use cigen::outputs::circleci::{
    UNPLANNED, WORKSPACE_DIR, checksum, key_start, restore_name, unpack_name,
};
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Rewrites `root`'s restores: `edges` with `--restores`, the `leaving` jobs, and each job's
/// hash file as `hashes` holds it (the bytes CircleCI's checksum reads).
pub fn apply(
    root: &mut Value,
    edges: &Edges,
    leaving: &BTreeSet<String>,
    hashes: &BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    for ((job, need), _) in edges.iter().filter(|(_, flag)| **flag == "--restores") {
        if leaving.contains(job) || !leaving.contains(need) {
            continue;
        }
        let Some(hash) = hashes.get(need) else {
            bail!("`{job}` restores `{need}`'s outputs, but there's no hash for `{need}`");
        };
        let steps = steps(root, job)?;
        fill_restore(steps, job, need, &checksum(hash))?;
        mark_skipped(steps, job, need, String::from_utf8_lossy(hash).trim())?;
    }
    if let Some(Value::Mapping(jobs)) = root.get_mut("jobs") {
        for (_, job) in jobs.iter_mut() {
            if let Some(Value::Sequence(steps)) = job.get_mut("steps") {
                tidy(steps);
            }
        }
    }
    Ok(())
}

fn steps<'a>(root: &'a mut Value, job: &str) -> Result<&'a mut Vec<Value>> {
    match root
        .get_mut("jobs")
        .and_then(|jobs| jobs.get_mut(job))
        .and_then(|job| job.get_mut("steps"))
    {
        Some(Value::Sequence(steps)) => Ok(steps),
        _ => bail!("`{job}` restores outputs, but the config has no steps for it"),
    }
}

/// The settings of the step of `kind` named `name`.
fn step<'a>(steps: &'a mut [Value], kind: &str, name: &str) -> Option<&'a mut Mapping> {
    steps.iter_mut().find_map(|step| match step.get_mut(kind) {
        Some(Value::Mapping(settings))
            if settings.get("name").and_then(Value::as_str) == Some(name) =>
        {
            Some(settings)
        }
        _ => None,
    })
}

fn fill_restore(steps: &mut [Value], job: &str, need: &str, sum: &str) -> Result<()> {
    let placeholder = format!("{}{UNPLANNED}-", key_start(need));
    let Some(Value::Sequence(keys)) = step(steps, "restore_cache", &restore_name(need))
        .and_then(|restore| restore.get_mut("keys"))
    else {
        bail!("`{job}` has no step restoring `{need}`'s outputs");
    };
    let mut filled = false;
    for key in keys.iter_mut() {
        if let Value::String(text) = key
            && text.starts_with(&placeholder)
        {
            *text = text.replacen(&placeholder, &format!("{}{sum}-", key_start(need)), 1);
            filled = true;
        }
    }
    if !filled {
        bail!("`{job}`'s restore of `{need}`'s outputs has no key to fill");
    }
    Ok(())
}

fn mark_skipped(steps: &mut [Value], job: &str, need: &str, hash: &str) -> Result<()> {
    let Some(unpack) = step(steps, "run", &unpack_name(need)) else {
        bail!("`{job}` has no step unpacking `{need}`'s outputs");
    };
    let env = unpack
        .entry("environment".into())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    let Value::Mapping(env) = env else {
        bail!("`{job}`'s unpack of `{need}`'s outputs has an `environment` that isn't a map");
    };
    env.insert("CIGEN_SKIPPED".into(), "1".into());
    env.insert("CIGEN_HASH".into(), hash.into());
    Ok(())
}

/// Drops every restore the plan left unfilled, and the attach when every unpack reads a cache
/// entry.
fn tidy(steps: &mut Vec<Value>) {
    let unfilled = format!("-{UNPLANNED}-branch:");
    steps.retain(|step| {
        !step
            .get("restore_cache")
            .and_then(|restore| restore.get("keys"))
            .and_then(Value::as_sequence)
            .is_some_and(|keys| {
                keys.iter()
                    .filter_map(Value::as_str)
                    .any(|key| key.starts_with("cigen-outputs-v1-") && key.contains(&unfilled))
            })
    });
    let unpacks: Vec<&Value> = steps
        .iter()
        .filter_map(|step| step.get("run"))
        .filter(|run| {
            run.get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| name.starts_with("Unpack ") && name.ends_with("'s outputs"))
        })
        .collect();
    let all_skipped = !unpacks.is_empty()
        && unpacks.iter().all(|run| {
            run.get("environment")
                .and_then(|env| env.get("CIGEN_SKIPPED"))
                .and_then(Value::as_str)
                .is_some_and(|skipped| !skipped.is_empty())
        });
    if all_skipped {
        steps.retain(|step| {
            step.get("attach_workspace")
                .and_then(|attach| attach.get("at"))
                .and_then(Value::as_str)
                != Some(WORKSPACE_DIR)
        });
    }
}

#[cfg(test)]
#[path = "restores_tests.rs"]
mod tests;
