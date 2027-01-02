//! Which of a CircleCI job's contexts with `when:` this pipeline attaches (#1119). The setup
//! job's "Choose contexts" step writes the choice to a file once (`cigen plan --write-contexts`).
//! The setup job's hashing and its plan read that file (`--contexts`). The plan's edit to each
//! entry's `context:` and the value it writes into the job's `CIGEN_PIPELINE_CONTEXTS` both come
//! from each context's one `attached`.

use super::pipeline::{Pipeline, runs_in};
use crate::schema::CigenConfig;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The choice for one pipeline.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chosen {
    /// Each job with contexts that depend on the pipeline, by the name it's generated as.
    pub jobs: BTreeMap<String, ChosenJob>,
    /// The jobs whose hash takes some of those jobs' choices ([`hash_readers`]), by generated
    /// name: the plan writes `CIGEN_PIPELINE_CONTEXTS` into each one's environment. Never an
    /// approval, which has no `jobs:` entry to hold it and no hash step to read it (#1131).
    pub readers: BTreeSet<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChosenJob {
    /// The id `cigen hash` knows the job by.
    pub config_id: String,
    pub contexts: Vec<ChosenContext>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChosenContext {
    pub name: String,
    /// Whether this pipeline attaches it: its `when:` names the pipeline.
    pub attached: bool,
    /// Whether it's trusted, and so left out of the job's hash.
    pub trusted: bool,
}

impl ChosenJob {
    /// The contexts its entry leaves out in this pipeline.
    pub fn removed(&self) -> impl Iterator<Item = &str> {
        (self.contexts.iter())
            .filter(|context| !context.attached)
            .map(|context| context.name.as_str())
    }

    /// The contexts its hash takes: those attached, less the trusted ones, sorted.
    pub fn hashed(&self) -> Vec<String> {
        let names: BTreeSet<&str> = (self.contexts.iter())
            .filter(|context| context.attached && !context.trusted)
            .map(|context| context.name.as_str())
            .collect();
        names.into_iter().map(str::to_string).collect()
    }
}

impl Chosen {
    /// `CIGEN_PIPELINE_CONTEXTS`: each job's hashed contexts by config id, as JSON. Instances of
    /// one config id are chosen alike (the same `when:`, the same pipeline).
    pub fn hashed_value(&self) -> String {
        let by_id: BTreeMap<&str, Vec<String>> = (self.jobs.values())
            .map(|job| (job.config_id.as_str(), job.hashed()))
            .collect();
        serde_json::to_string(&by_id).expect("a map of strings serializes")
    }

    pub fn read(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| {
            format!(
                "reading {}, where the setup job's \"Choose contexts\" step writes the contexts this pipeline attaches",
                path.display()
            )
        })?;
        serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let text = serde_json::to_string_pretty(self).expect("the choice serializes");
        std::fs::write(path, format!("{text}\n"))
            .with_context(|| format!("writing {}", path.display()))
    }
}

/// Chooses for `pipeline`. `config` must have its jobs expanded (one per instance, as
/// generated), as `cigen flags` reads it.
pub fn choose(config: &CigenConfig, pipeline: &Pipeline) -> Result<Chosen> {
    let mut chosen = Chosen::default();
    for (name, job) in &config.jobs {
        if job.pipeline_contexts.is_empty() {
            continue;
        }
        let workflow = job.workflow.as_deref().unwrap_or_default();
        chosen.jobs.insert(
            name.clone(),
            ChosenJob {
                config_id: job.config_id.clone().unwrap_or_else(|| name.clone()),
                contexts: (job.pipeline_contexts.iter())
                    .map(|context| ChosenContext {
                        name: context.name.clone(),
                        attached: runs_in(&context.when, workflow, pipeline),
                        trusted: context.trust.is_some(),
                    })
                    .collect(),
            },
        );
    }
    chosen.readers = hash_readers(config)?;
    Ok(chosen)
}

/// The jobs that run only from a plan (`ungated.yml` leaves them out): each job with contexts
/// that depend on the pipeline, whose entry the plan edits, trusted or not, and every job that
/// needs one at any depth, approvals included, by generated name.
pub fn plan_only(config: &CigenConfig) -> Result<BTreeSet<String>> {
    let start = (config.jobs.iter())
        .filter(|(_, job)| !job.pipeline_contexts.is_empty())
        .map(|(name, _)| name.clone())
        .collect();
    with_dependents(config, start)
}

/// The jobs whose hash takes a choice: each job with an untrusted context with `when:`
/// (`hashes_choice`), and every job that needs one at any depth, by generated name. The needs
/// are followed through an approval, since a job behind one hashes what the approval waits for,
/// but an approval itself is left out: it has no hash step, and no `jobs:` entry for the plan to
/// write into (#1131).
pub fn hash_readers(config: &CigenConfig) -> Result<BTreeSet<String>> {
    let start = (config.jobs.iter())
        .filter(|(_, job)| crate::config::pipeline_contexts::hashes_choice(job))
        .map(|(name, _)| name.clone())
        .collect();
    let mut readers = with_dependents(config, start)?;
    readers.retain(|name| !(config.jobs.get(name)).is_some_and(crate::skip_flow::is_approval));
    Ok(readers)
}

/// `start` and every job that needs one of them at any depth (the needs the hasher follows).
fn with_dependents(config: &CigenConfig, mut jobs: BTreeSet<String>) -> Result<BTreeSet<String>> {
    if jobs.is_empty() {
        return Ok(jobs);
    }
    let needs = crate::orchestrator::hashed_needs(config)?;
    loop {
        let more: Vec<String> = (needs.iter())
            .filter(|(job, _)| !jobs.contains(*job))
            .filter(|(_, needs)| needs.iter().any(|need| jobs.contains(need)))
            .map(|(job, _)| job.clone())
            .collect();
        if more.is_empty() {
            return Ok(jobs);
        }
        jobs.extend(more);
    }
}
