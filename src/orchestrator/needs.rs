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

/// `job id → what its hash folds in`, as generated: a needed job's config id when the job waits
/// for every instance of it (or it has no matrix), and otherwise the names of the instances it
/// waits for, so `test-amd64` with `needs: ['build-${{ matrix.arch }}']` hashes `build-amd64`
/// alone. A job hashed as one instance (`cigen hash --matrix`) has that instance's needs.
pub fn hashed_needs(config: &CigenConfig) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let dag =
        JobDAG::build(config).context("Failed to build dependency graph from job definitions")?;
    let jobs = dag.jobs();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for concrete in jobs.values() {
        *counts.entry(&concrete.job_id).or_default() += 1;
    }
    // Per dependent, per needed config id, the instances it waits for.
    let mut waits: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = config
        .jobs
        .keys()
        .map(|id| (id.clone(), BTreeMap::new()))
        .collect();
    for concrete in jobs.values() {
        // A job that stands for one instance waits for what that instance waits for.
        let standing_for = config
            .jobs
            .get(&concrete.job_id)
            .and_then(|job| job.matrix_instance.as_deref());
        if standing_for.is_some_and(|instance| instance != concrete.instance_id) {
            continue;
        }
        let entry = waits.entry(concrete.job_id.clone()).or_default();
        for need in &concrete.job.needs {
            if let Some(needed) = jobs.get(need) {
                entry
                    .entry(needed.job_id.clone())
                    .or_default()
                    .insert(need.clone());
            }
        }
    }
    Ok(waits
        .into_iter()
        .map(|(job, needed)| {
            let folded = needed
                .into_iter()
                .flat_map(|(needed, instances)| {
                    if instances.len() == counts[needed.as_str()] {
                        vec![needed]
                    } else {
                        instances.into_iter().collect()
                    }
                })
                .collect();
            (job, folded)
        })
        .collect())
}
