//! A job's definition digest (#671): what a generated workflow was generated from, as far as
//! one job goes. A workflow not regenerated after its config changed (someone edited
//! `.cigen/`, or a file a `.star` script reads, and didn't run `cigen generate`) runs the job
//! as it was, while `cigen hash` reads the config as it is now: its pass would be recorded
//! under the new definition's hash, and once the workflow is regenerated, the job would skip
//! without the new definition ever running. So `generate` writes each job's digest into the
//! workflow, `cigen hash` computes it again, and when they differ the job's hash is a value
//! used once: the job runs, and its pass matches no later run.
//!
//! The digest covers the parts of the config the job's hash covers: its definition (its modules'
//! parameters included), its workflow's settings and default runner, the top level's
//! `strict_inputs`, and the commands, services
//! and provider blocks it uses. Not what its modules expand to, which the modules digest
//! (`--modules-digest`) covers, so a job with a cigen `matrix:` its modules read gets a digest
//! without an entry. Not cigen's version, which the workflow pins, and not files: a `.star`
//! script's data files count through the definition they evaluate to. An edit to the generated
//! workflow alone isn't seen: `cigen generate --check` finds it.
//!
//! A job's digest also folds in the digests of the jobs its hash takes in (its `needs`, through
//! theirs): a need generated from an older config ran its old commands, so a job that needs it
//! ran against them, and its pass must not count either.

use crate::schema::CigenConfig;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// `job_id`'s definition digest in `config`, its needs' included: 16 hex digits.
pub fn definition_digest(config: &CigenConfig, job_id: &str) -> Result<String> {
    let needs = crate::hashing::never_skips::needed_jobs(config);
    Digests::new(config, &needs).of(job_id)
}

/// Every job's definition digest in `config`, by job id.
pub fn definition_digests(config: &CigenConfig) -> Result<BTreeMap<String, String>> {
    let needs = crate::hashing::never_skips::needed_jobs(config);
    let mut digests = Digests::new(config, &needs);
    let ids: Vec<&String> = config.jobs.keys().collect();
    ids.into_iter()
        .map(|id| Ok((id.clone(), digests.of(id)?)))
        .collect()
}

/// Digests computed once each, a job's after its needs'.
struct Digests<'a> {
    config: &'a CigenConfig,
    needs: &'a BTreeMap<String, BTreeSet<String>>,
    done: BTreeMap<String, String>,
    open: BTreeSet<String>,
}

impl<'a> Digests<'a> {
    fn new(config: &'a CigenConfig, needs: &'a BTreeMap<String, BTreeSet<String>>) -> Self {
        Self {
            config,
            needs,
            done: BTreeMap::new(),
            open: BTreeSet::new(),
        }
    }

    fn of(&mut self, job_id: &str) -> Result<String> {
        if let Some(digest) = self.done.get(job_id) {
            return Ok(digest.clone());
        }
        // The graph has no cycles (the DAG refuses them); a need met again adds nothing.
        if !self.open.insert(job_id.to_string()) {
            return Ok(String::new());
        }
        let mut hasher = Sha256::new();
        hasher.update(own_digest(self.config, job_id)?.as_bytes());
        let needs = self.needs.get(job_id).cloned().unwrap_or_default();
        for need in needs
            .iter()
            .filter(|need| self.config.jobs.contains_key(*need))
        {
            hasher.update(b"\0needs\0");
            hasher.update(need.as_bytes());
            hasher.update([0u8]);
            hasher.update(self.of(need)?.as_bytes());
        }
        self.open.remove(job_id);
        let digest = hex::encode(hasher.finalize())[..16].to_string();
        self.done.insert(job_id.to_string(), digest.clone());
        Ok(digest)
    }
}

/// `job_id`'s own part of the digest: its definition and the config parts it uses.
fn own_digest(config: &CigenConfig, job_id: &str) -> Result<String> {
    let job = (config.jobs.get(job_id)).with_context(|| format!("job `{job_id}` isn't defined"))?;
    let workflow = job.workflow.clone().unwrap_or_else(|| "ci".to_string());
    let mut hasher = Sha256::new();
    hasher.update(b"cigen definition 1\0");
    hasher.update(workflow.as_bytes());
    hasher.update(b"\0job\0");
    let hashed = crate::modules::services::hashed_job(job);
    hasher.update(super::hasher::job_json::hashed_json(hashed.as_ref())?.as_bytes());
    if let Some(settings) = config.workflows.get(&workflow) {
        // Not `runner_speedups`, which changes how fast a job runs, never what it does: turning
        // a speedup on or off reruns no job. Nor `local_clone`, which changes only where the
        // checkout's objects come from.
        let settings = crate::schema::WorkflowConfig {
            runs_on: None,
            runner_speedups: None,
            local_clone: None,
            ..settings.clone()
        };
        hasher.update(b"\0workflow\0");
        hasher.update(crate::inputs::canonical_json(&settings)?.as_bytes());
    }
    // The top level's `strict_inputs` decides, as a workflow's and a job's do, which steps the
    // job's hash sets aside.
    if let Some(strict) = config.strict_inputs {
        hasher.update(b"\0strict-inputs\0");
        hasher.update(if strict { b"true" as &[u8] } else { b"false" });
    }
    if let Some(runner) = config.default_runs_on(job) {
        hasher.update(b"\0default-runs-on\0");
        hasher.update(crate::inputs::canonical_json(runner)?.as_bytes());
    }
    for (label, json) in crate::inputs::config_entries(config, job_id, job)? {
        hasher.update(b"\0part\0");
        hasher.update(label.as_bytes());
        hasher.update([0u8]);
        hasher.update(json.as_bytes());
    }
    Ok(hex::encode(hasher.finalize()))
}

/// The warning for `job_id`, whose workflow was generated with `generated` and whose config
/// now gives `current`.
pub fn stale_warning(job_id: &str, generated: &str, current: &str) -> String {
    format!(
        "job `{job_id}`'s generated workflow is older than its config (definition digest \
         {generated}, now {current}): run `cigen generate` and commit what it writes. Until \
         then the job runs every time, as it was generated, and records no pass a later run \
         can use"
    )
}
