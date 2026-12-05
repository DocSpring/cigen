//! Every job's `needs` as cigen generates them, by config id: the needs a job names, resolved to
//! the jobs they match (a matrix job's instances, with stage prefixing), and the jobs of every
//! stage its own stage needs (`stages: [{ name: post, needs: [pre] }]`). Hashing and the skip
//! flow read needs from here, so a job reruns when any job it waits for in CI would, the ones its
//! stage brings in included.

use super::dag::JobDAG;
use crate::schema::CigenConfig;
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};

/// `job id → the jobs it needs`, by config id, as generated: a need on one instance of a matrix
/// job counts as a need on the job (whose hash covers every instance). Works on a config as
/// written and on one the core expanded (one job per instance), where the ids are instances'.
pub fn generated_needs(config: &CigenConfig) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let dag =
        JobDAG::build(config).context("Failed to build dependency graph from job definitions")?;
    let jobs = dag.jobs();
    let mut needs: BTreeMap<String, BTreeSet<String>> = config
        .jobs
        .keys()
        .map(|id| (id.clone(), BTreeSet::new()))
        .collect();
    for concrete in jobs.values() {
        let entry = needs.entry(concrete.job_id.clone()).or_default();
        for need in &concrete.job.needs {
            if let Some(needed) = jobs.get(need) {
                entry.insert(needed.job_id.clone());
            }
        }
    }
    Ok(needs)
}
