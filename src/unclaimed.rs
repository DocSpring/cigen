//! Tracked files no job claims (`cigen unclaimed`). A file a job uses but doesn't list as an
//! input is a false skip waiting to happen: change it and the job skips on a stale pass. This
//! lists every file git tracks that no job's hash reads, so a person or an agent can see a
//! missing input before it costs one.
//!
//! "Claimed" means exactly what the hash reads: each job is hashed with `hash_job`, as
//! `cigen explain` hashes it, and every file it reports (declared inputs, and the toolchain
//! pins, lockfiles, module files and step-named files cigen derives) is claimed. A cigen
//! `matrix:` job is hashed once per instance, since each instance's inputs can differ. Floating
//! toolchains aren't resolved, so nothing is fetched: what they resolve to changes a hash, not
//! which files it reads. The config's own files are counted on their own, since they reach the
//! hash through each job's definition rather than as files, and the config's `unclaimed` globs
//! name the files left out on purpose.

use crate::hashing::floating::{ReplayChannels, Source, with_source};
use crate::hashing::{FileHasher, JobHash, PipelineValues, hash_job};
use crate::pathspec::{files_under, list_files, slash};
use crate::schema::CigenConfig;
use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;

/// What `cigen unclaimed` found.
#[derive(Debug, Serialize, PartialEq)]
pub struct Unclaimed {
    /// The tracked files no job's hash reads, that the config isn't and `unclaimed` doesn't
    /// name, sorted.
    pub files: Vec<String>,
    /// How many files git tracks.
    pub tracked: usize,
    /// How many of them some job's hash reads.
    pub claimed: usize,
    /// How many of the rest are the config's own files.
    pub config: usize,
    /// How many of the rest the config's `unclaimed` globs name.
    pub ignored: usize,
    /// The `unclaimed` globs that match no tracked file, so may be stale.
    pub unused_patterns: Vec<String>,
}

/// The tracked files under `root` that no job in `config` (loaded from `config_path`) claims.
pub fn unclaimed(config: &CigenConfig, config_path: &Path, root: &Path) -> Result<Unclaimed> {
    let tracked = all_files(root, Path::new(""))?;
    let claimed = claimed_files(config, root)?;
    let config_files = config_files(config_path, root)?;
    let mut ignored = BTreeSet::new();
    let mut unused_patterns = Vec::new();
    for pattern in &config.unclaimed {
        let matched = list_files(root, pattern)
            .with_context(|| format!("matching the `unclaimed` glob `{pattern}`"))?;
        if matched.is_empty() {
            unused_patterns.push(pattern.clone());
        }
        ignored.extend(matched.iter().map(|path| slash(path)));
    }

    let mut files = Vec::new();
    let (mut claimed_count, mut config_count, mut ignored_count) = (0, 0, 0);
    for file in &tracked {
        if claimed.contains(file) {
            claimed_count += 1;
        } else if config_files.contains(file) {
            config_count += 1;
        } else if ignored.contains(file) {
            ignored_count += 1;
        } else {
            files.push(file.clone());
        }
    }
    Ok(Unclaimed {
        files,
        tracked: tracked.len(),
        claimed: claimed_count,
        config: config_count,
        ignored: ignored_count,
        unused_patterns,
    })
}

/// Every file some job's hash reads.
fn claimed_files(config: &CigenConfig, root: &Path) -> Result<BTreeSet<String>> {
    let pipeline = PipelineValues::default();
    let mut file_hasher = FileHasher::new(None);
    let mut claimed = BTreeSet::new();
    let source = Source::Fixed {
        channels: Rc::new(ReplayChannels::default()),
    };
    with_source(source, || -> Result<()> {
        for (job_id, job) in &config.jobs {
            let entries = match job.matrix {
                Some(_) => crate::orchestrator::job_instances(config, job_id)?
                    .into_iter()
                    .map(|instance| serde_json::to_string(&instance.matrix_values).map(Some))
                    .collect::<serde_json::Result<Vec<_>>>()?,
                None => vec![None],
            };
            for entry in entries {
                let hashed = hash_job(
                    config,
                    job_id,
                    root,
                    &mut file_hasher,
                    None,
                    None,
                    entry.as_deref(),
                    &pipeline,
                )
                .with_context(|| format!("hashing job `{job_id}`"))?;
                claimed.extend(files_read(&hashed));
            }
        }
        Ok(())
    })?;
    Ok(claimed)
}

/// The files a job's hash read, as `cigen explain` lists them.
fn files_read(job: &JobHash) -> impl Iterator<Item = String> + '_ {
    let declared = job
        .inputs
        .iter()
        .flat_map(|input| &input.patterns)
        .flat_map(|pattern| pattern.files.iter().cloned());
    let derived_files = job.derived.files.iter().map(|file| file.path.clone());
    let derived_patterns = job
        .derived
        .patterns
        .iter()
        .flat_map(|pattern| pattern.files.iter().cloned());
    declared.chain(derived_files).chain(derived_patterns)
}

/// The config's tracked files: the `cigen.yml`, or everything under `.cigen/`.
fn config_files(config_path: &Path, root: &Path) -> Result<BTreeSet<String>> {
    let path = std::fs::canonicalize(config_path)
        .with_context(|| format!("Failed to resolve path {}", config_path.display()))?;
    let Ok(relative) = path.strip_prefix(root) else {
        // A config outside the project (`--config ../cigen.yml`) isn't one of its files.
        return Ok(BTreeSet::new());
    };
    if path.is_dir() {
        all_files(root, relative)
    } else {
        Ok(BTreeSet::from([slash(relative)]))
    }
}

/// Every tracked file under `dir`, as git writes the path.
fn all_files(root: &Path, dir: &Path) -> Result<BTreeSet<String>> {
    Ok(files_under(root, dir)?
        .iter()
        .map(|path| slash(path))
        .collect())
}
