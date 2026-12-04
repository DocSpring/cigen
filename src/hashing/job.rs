//! A job's hash, and what went into it. `cigen hash --job` prints the hash; `cigen explain`
//! prints the rest. Both come from `hash_job`, so the explanation always describes the hash.

use super::files::FileHasher;
use crate::config::{ConfigError, suggest};
use crate::inputs::{self, LOCKFILES, TOOLCHAIN_PINS};
use crate::pathspec::list_files;
use crate::schema::CigenConfig;
use anyhow::{Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

/// A job's hash and everything it covers.
#[derive(Debug, Serialize)]
pub struct JobHash {
    pub job: String,
    pub workflow: String,
    /// The job's `inputs`, in order, with `@group`s expanded and the files each pattern matched
    pub inputs: Vec<DeclaredInput>,
    /// What cigen adds on top of `inputs` (see `crate::inputs`)
    pub derived: DerivedInputs,
    /// Hashed besides the inputs: they change what the job does
    pub also_hashed: Vec<String>,
    pub hash: String,
}

/// One entry of a job's `inputs`.
#[derive(Debug, Serialize)]
pub struct DeclaredInput {
    /// As written: a pattern, or `@group`
    pub entry: String,
    /// The patterns it stands for, in the order they're hashed
    pub patterns: Vec<PatternFiles>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PatternFiles {
    pub pattern: String,
    /// Files relative to the project root, sorted
    pub files: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct DerivedInputs {
    /// Parts of the config, by label: `command:<name>`, `service:<name>`, `provider:<name>`,
    /// `package.json:packageManager`
    pub config: Vec<String>,
    pub files: Vec<DerivedFile>,
    /// Patterns of the files the job's modules contribute, with the files they match
    pub modules: Vec<PatternFiles>,
}

#[derive(Debug, Serialize)]
pub struct DerivedFile {
    pub path: String,
    /// Why it's an input: `toolchain pin`, `lockfile`, or `named in a step`
    pub reason: &'static str,
}

/// Hashes `job_id`. `base_dir` is the project root, where patterns and step paths are looked up.
/// `modules_digest` is the digest of the job's module expansions that its generated CI config
/// passes (`--modules-digest`); it goes into the hash, with a warning when this cigen expands
/// the job's modules differently.
pub fn hash_job(
    config: &CigenConfig,
    job_id: &str,
    base_dir: &Path,
    files: &mut FileHasher,
    modules_digest: Option<&str>,
) -> Result<JobHash> {
    let job = config
        .jobs
        .get(job_id)
        .ok_or_else(|| unknown_job(config, job_id))?;
    let workflow = job.workflow.clone().unwrap_or_else(|| "ci".to_string());

    let mut hasher = Sha256::new();
    hasher.update(env!("CARGO_PKG_VERSION").as_bytes());
    hasher.update(job_id.as_bytes());
    hasher.update([0u8]);
    hasher.update(workflow.as_bytes());

    hasher.update([0u8]);
    hasher.update(inputs::canonical_json(job)?.as_bytes());

    // The workflow's settings (environment, provider blocks) can change what the job does.
    let workflow_settings = config
        .workflows
        .get(&workflow)
        .map(inputs::canonical_json)
        .transpose()?
        .unwrap_or_default();
    hasher.update(b"\0workflow\0");
    hasher.update(workflow_settings.as_bytes());

    let derived = inputs::derive(config, job_id, base_dir)?;
    for (label, json) in &derived.config {
        hasher.update(b"\0derived\0");
        hasher.update(label.as_bytes());
        hasher.update([0u8]);
        hasher.update(json.as_bytes());
    }
    for rel in &derived.files {
        let digest = files.hash_file(&base_dir.join(rel), Path::new(rel))?;
        hasher.update(b"\0file\0");
        hasher.update(rel.as_bytes());
        hasher.update([0u8]);
        hasher.update(&digest);
    }

    let mut patterns = PatternHasher::default();
    let mut module_inputs = Vec::new();
    for pattern in &derived.patterns {
        let (digest, found) = patterns.hash(pattern, base_dir, files)?;
        hasher.update(b"\0module-input\0");
        hasher.update(pattern.as_bytes());
        hasher.update([0u8]);
        hasher.update(&digest);
        module_inputs.push(found);
    }
    let mut also_hashed = vec![
        format!("cigen {}", env!("CARGO_PKG_VERSION")),
        format!("the job's definition (workflows.{workflow}.jobs.{job_id})"),
        format!("the settings of workflow `{workflow}`"),
    ];
    if let Some(generated) = modules_digest {
        if generated != derived.modules_digest {
            warn_stale_modules(job_id, generated, &derived.modules_digest);
        }
        hasher.update(b"\0modules-digest\0");
        hasher.update(generated.as_bytes());
        also_hashed.push(format!("the generated config's modules digest {generated}"));
    }

    let mut declared = Vec::new();
    for entry in &job.inputs {
        let (tag, name, digest, matched) = match entry.strip_prefix('@') {
            Some(group) => {
                let mut list = config
                    .input_group_patterns(group)
                    .with_context(|| format!("Job '{job_id}' uses `@{group}`"))?;
                list.sort();
                let mut group_hasher = Sha256::new();
                group_hasher.update(group.as_bytes());
                group_hasher.update([0u8]);
                if list.is_empty() {
                    group_hasher.update(b"empty-group");
                }
                let mut matched = Vec::new();
                for pattern in &list {
                    let (digest, found) = patterns.hash(pattern, base_dir, files)?;
                    group_hasher.update(pattern.as_bytes());
                    group_hasher.update([0u8]);
                    group_hasher.update(&digest);
                    matched.push(found);
                }
                ("group", group, group_hasher.finalize().to_vec(), matched)
            }
            None => {
                let (digest, found) = patterns.hash(entry, base_dir, files)?;
                ("pattern", entry.as_str(), digest, vec![found])
            }
        };
        hasher.update(tag.as_bytes());
        hasher.update([0u8]);
        hasher.update(name.as_bytes());
        hasher.update([0u8]);
        hasher.update(&digest);
        declared.push(DeclaredInput {
            entry: entry.clone(),
            patterns: matched,
        });
    }

    Ok(JobHash {
        job: job_id.to_string(),
        workflow: workflow.clone(),
        inputs: declared,
        derived: DerivedInputs {
            config: derived.config.into_iter().map(|(label, _)| label).collect(),
            files: derived
                .files
                .into_iter()
                .map(|path| DerivedFile {
                    reason: reason(&path),
                    path,
                })
                .collect(),
            modules: module_inputs,
        },
        also_hashed,
        hash: hex::encode(hasher.finalize()),
    })
}

fn warn_stale_modules(job_id: &str, generated: &str, current: &str) {
    let current = if current.is_empty() {
        "nothing"
    } else {
        current
    };
    eprintln!(
        "warning: job `{job_id}`'s CI config was generated with modules digest {generated}, \
         but this cigen expands its modules to {current}. Regenerate the CI config with the cigen \
         version CI runs. The job's hash covers both, so it won't reuse a pass meanwhile."
    );
}

fn reason(path: &str) -> &'static str {
    if TOOLCHAIN_PINS.contains(&path) {
        "toolchain pin"
    } else if LOCKFILES.contains(&path) {
        "lockfile"
    } else {
        "named in a step"
    }
}

fn unknown_job(config: &CigenConfig, job_id: &str) -> ConfigError {
    let ids: Vec<&str> = config.jobs.keys().map(String::as_str).collect();
    let error = ConfigError::new(format!("there's no job named `{job_id}`"));
    match suggest::closest(job_id, &ids) {
        Some(close) => error.suggest(format!("did you mean `{close}`?")),
        None => error.suggest(format!("Jobs: {}.", ids.join(", "))),
    }
}

/// Pattern digests, each pattern listed and hashed once per run.
#[derive(Default)]
struct PatternHasher {
    done: BTreeMap<String, (Vec<u8>, PatternFiles)>,
}

impl PatternHasher {
    fn hash(
        &mut self,
        pattern: &str,
        base_dir: &Path,
        files: &mut FileHasher,
    ) -> Result<(Vec<u8>, PatternFiles)> {
        if let Some((digest, found)) = self.done.get(pattern) {
            return Ok((digest.clone(), found.clone()));
        }
        let matched = list_files(base_dir, pattern)?;
        let mut aggregate = Sha256::new();
        if matched.is_empty() {
            aggregate.update(b"empty");
        }
        for rel in &matched {
            let digest = files.hash_file(&base_dir.join(rel), rel)?;
            aggregate.update(rel.to_string_lossy().as_bytes());
            aggregate.update([0u8]);
            aggregate.update(&digest);
        }
        let result = (
            aggregate.finalize().to_vec(),
            PatternFiles {
                pattern: pattern.to_string(),
                files: matched
                    .iter()
                    .map(|rel| rel.to_string_lossy().replace('\\', "/"))
                    .collect(),
            },
        );
        self.done.insert(pattern.to_string(), result.clone());
        Ok(result)
    }
}
