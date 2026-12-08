//! The directories a job's steps name that cigen can't place, so it can't tell which files
//! they reach: such a job (or matrix instance) always runs.

use crate::schema::CigenConfig;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};

/// Directories `job_id`'s steps name that cigen can't place (an expression, a variable), so it
/// can't tell which files they reach: the job must always run. A `matrix:` job's are those of
/// any of its instances ([`unplaced_instances`]).
pub fn unplaced_directories(config: &CigenConfig, job_id: &str) -> Result<BTreeSet<String>> {
    Ok(unplaced_instances(config, job_id)?
        .into_values()
        .flatten()
        .collect())
}

/// The jobs `job_id` is generated as that name a directory cigen can't place, each with what
/// it can't place. A `matrix:` job runs as its instances, each with its entry's values in its
/// steps, so each instance is walked as generating it walks them (`orchestrator::job_instances`,
/// which `JobDAG::build` and `expand_instances` use too): `cargo +${{ matrix.toolchain }} test`
/// reads as `cargo +stable test`, and only an instance whose own steps can't be placed is named.
pub fn unplaced_instances(
    config: &CigenConfig,
    job_id: &str,
) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let Some(job) = config.jobs.get(job_id) else {
        return Ok(Default::default());
    };
    let jobs = match job.matrix {
        Some(_) => crate::orchestrator::job_instances(config, job_id)?
            .into_iter()
            .map(|instance| (instance.instance_id, instance.job))
            .collect(),
        None => vec![(job_id.to_string(), job.clone())],
    };
    let mut unplaced = BTreeMap::new();
    for (name, job) in jobs {
        let mut walk = super::steps::Walk::new(None);
        walk.job(config, &job, &super::commands_used(config, &job)?)?;
        if !walk.unplaced.is_empty() {
            unplaced.insert(name, walk.unplaced);
        }
    }
    Ok(unplaced)
}
