//! What a job's steps and keys hold that cigen can't read, so it can't tell which files they
//! reach: refused under `strict_inputs` with no `trust_inputs`, such a job (or matrix instance)
//! always runs.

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
    let mut unplaced = BTreeMap::new();
    for (name, _, walk) in walks(config, job_id, None)? {
        if !walk.unplaced.is_empty() {
            unplaced.insert(name, walk.unplaced);
        }
    }
    Ok(unplaced)
}

/// What cigen refuses in `job_id`'s steps and keys, in any of the jobs it's generated as, each
/// once, where it came from and what became of it, and every trusted step or key the walk read.
/// With `root`, the project's files decide too (a symbolic link, a local action it can't place),
/// as when the job is hashed; without, the config alone.
pub fn refusals(
    config: &CigenConfig,
    job_id: &str,
    root: Option<&std::path::Path>,
) -> Result<(Vec<super::trust::Refusal>, BTreeSet<super::trust::Origin>)> {
    let mut refusals = Vec::new();
    let mut trusted = BTreeSet::new();
    for (_, job, walk) in walks(config, job_id, root)? {
        refusals.extend(walk.refusals);
        trusted.extend(walk.trusted);
        if let Some(root) = root {
            let commands = super::commands_used(config, &job)?;
            let submodules = crate::pathspec::submodule_pins(root)?
                .into_keys()
                .map(|path| crate::pathspec::slash(&path))
                .collect();
            let policy = super::trust::Policy::of(config, job_id, &job);
            let (_, refused) =
                super::named::in_steps(config, job_id, &job, &commands, root, submodules)?;
            for (origin, why) in refused {
                if origin.trusted.is_some() {
                    trusted.insert(origin.clone());
                }
                let handling = policy.handling(&origin);
                refusals.push(super::trust::Refusal {
                    origin,
                    why,
                    handling,
                });
            }
        }
    }
    refusals.sort();
    refusals.dedup();
    Ok((refusals, trusted))
}

/// Each job `job_id` is generated as, by name, with its steps walked from the config alone, or
/// with the files of the project at `root` too.
fn walks<'a>(
    config: &CigenConfig,
    job_id: &str,
    root: Option<&'a std::path::Path>,
) -> Result<Vec<(String, crate::schema::Job, super::steps::Walk<'a>)>> {
    let Some(job) = config.jobs.get(job_id) else {
        return Ok(Vec::new());
    };
    let jobs = match job.matrix {
        Some(_) => crate::orchestrator::job_instances(config, job_id)?
            .into_iter()
            .map(|instance| (instance.instance_id, instance.job))
            .collect(),
        None => vec![(job_id.to_string(), job.clone())],
    };
    let mut walks = Vec::new();
    for (name, job) in jobs {
        let mut walk = super::steps::Walk::new(root);
        if let Some(root) = root {
            let submodules = crate::pathspec::submodule_pins(root)?
                .into_keys()
                .map(|path| crate::pathspec::slash(&path))
                .collect();
            walk = walk.with_submodules(submodules);
            // What the job's modules run may install git hooks, as when it's hashed.
            if let Ok(modules) = crate::modules::for_job(config, job_id, root) {
                walk.modules_ran(&modules.runs);
            }
        }
        walk.uploads = super::steps::needed_uploads(config, job_id, root);
        walk.job(config, job_id, &job, &super::commands_used(config, &job)?)?;
        walks.push((name, job, walk));
    }
    Ok(walks)
}
