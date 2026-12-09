//! A job's hash, and what went into it. `cigen hash --job` prints the hash; `cigen explain`
//! prints the rest. Both come from `hash_job`, so the explanation always describes the hash.

use super::files::FileHasher;
use super::hasher::JobHasher;
use super::matrix;
use super::pipeline::PipelineValues;
use crate::config::{ConfigError, suggest};
use crate::inputs::{LOCKFILES, PACKAGE_FILES, TOOLCHAIN_PINS};
use crate::schema::CigenConfig;
use anyhow::Result;
use serde::Serialize;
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
    /// The jobs it `needs`, each with its own hash
    pub needs: Vec<NeededJob>,
    /// Hashed besides the inputs: they change what the job does
    pub also_hashed: Vec<String>,
    /// Whether the job runs a matrix: GitHub's own (a `strategy` in its `github:` block) or a
    /// cigen `matrix:`. Each entry is hashed in, so each has its own hash.
    pub runs_matrix: bool,
    /// The matrix entry hashed in (`--matrix`), with its keys sorted
    pub matrix_entry: Option<serde_json::Value>,
    /// For an entry of GitHub's own matrix, the job's hash without the entry: the hash the
    /// planner looks the whole matrix's pass up under (`cigen hash --unit-output`)
    #[serde(skip)]
    pub unit_hash: Option<String>,
    /// The pipeline values the job uses, hashed in (`--pipeline-value`)
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pipeline_values: BTreeMap<String, String>,
    pub hash: String,
    /// The settings the job's templates touched, and where each came from
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<crate::schema::TemplateOrigin>,
    /// Why the job never skips, though it has a hash: it gets no skip flow (`cigen::skip_flow`),
    /// so it runs on every commit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub always_runs: Option<String>,
    /// The exact release each Node, Python, uv or Go version resolved to (`22` → `22.12.0`;
    /// `python:3.12` → `3.12.8`), which the planner hands the job. `cigen explain` names it in `also_hashed`.
    #[serde(skip)]
    pub node_releases: std::collections::BTreeMap<String, String>,
    /// The same releases by the hash step's output a setup step reads
    /// (`node_release_<digest>` → `22.12.0`).
    #[serde(skip)]
    pub release_outputs: std::collections::BTreeMap<String, String>,
    /// The image references that name a tag (`rust:latest`), not a digest, that the job and the
    /// jobs it needs run in or beside: their digests were resolved, and can move.
    #[serde(skip)]
    pub image_tags: Vec<String>,
    /// The actions by tag or branch (`actions/setup-node@v4`), not commit, that the job and the
    /// jobs it needs use: their commits were resolved, and can move.
    #[serde(skip)]
    pub action_tags: Vec<String>,
    /// What in the job's hash, or a needed job's, is used once, as `explain` describes it: a
    /// hash holding one never matches a pass, so the job never skips.
    #[serde(skip)]
    pub used_once: Vec<String>,
    /// The checksum each Rust channel resolved to while hashing the job, its needed jobs'
    /// included (`stable` → sha256), which the planner hands the job (`CIGEN_RUST_CHANNELS`).
    #[serde(skip)]
    pub rust_channels: std::collections::BTreeMap<String, String>,
    /// The job's own Rust channels among them: the toolchains it installs, which
    /// `cigen check-toolchains` compares with what rustup installed before the job records.
    #[serde(skip)]
    pub own_rust_channels: std::collections::BTreeMap<String, String>,
    /// The commit each action's tag or branch resolved to, its needed jobs' included
    /// (`actions/setup-node@v4` → commit), which the planner hands the job (`CIGEN_ACTION_REFS`).
    #[serde(skip)]
    pub action_refs: std::collections::BTreeMap<String, String>,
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
    /// Submodules it counts, each by the commit it's pinned to, sorted
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub submodules: Vec<Submodule>,
    /// The excludes that apply to it, each with the files it took out of `files` and
    /// `submodules` (#346)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub excluded: Vec<ExcludedFiles>,
    /// The links to directories whose text counts with the files (#539), each as
    /// `<link> -> <text>`, sorted
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
}

/// An exclude and what it removed from a pattern's files.
#[derive(Debug, Clone, Serialize)]
pub struct ExcludedFiles {
    pub pattern: String,
    /// The list it was written in: `@<group>`, or `inputs` for the job's own
    pub from: String,
    /// Files and submodule paths it removed, sorted
    pub files: Vec<String>,
}

/// A submodule an input counts: its path relative to the project root, and the commit the
/// index pins it to.
#[derive(Debug, Clone, Serialize)]
pub struct Submodule {
    pub path: String,
    pub pin: String,
}

#[derive(Debug, Serialize)]
pub struct DerivedInputs {
    /// Parts of the config, by label: `command:<name>`, `service:<name>`, `provider:<name>`,
    /// `package.json:packageManager`
    pub config: Vec<String>,
    pub files: Vec<DerivedFile>,
    /// Patterns of tracked files: those the job's modules contribute, and every `package.json`
    pub patterns: Vec<DerivedPattern>,
    /// For a job that lists `toolchains`: each toolchain, whether the job hashes its lockfiles and pins, and why
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub toolchains: Vec<crate::inputs::narrow::Choice>,
}

#[derive(Debug, Serialize)]
pub struct DerivedPattern {
    pub pattern: String,
    /// Why it's an input: `from a module`, `every package.json`, or listed by a step's compgen
    pub reason: &'static str,
    /// Files relative to the project root, sorted
    pub files: Vec<String>,
    /// Submodules it names itself, each by its pin: a pattern cigen adds never reaches inside
    /// one
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub submodules: Vec<Submodule>,
    /// The job's modules, for a pattern from a module: explain names them beside a file an
    /// exclude covers but can't remove (#346). Not in the JSON.
    #[serde(skip)]
    pub modules: Vec<String>,
}

impl DerivedPattern {
    pub(super) fn new(found: PatternFiles) -> Self {
        let reason = if PACKAGE_FILES.contains(&found.pattern.as_str()) {
            "every package.json"
        } else {
            "from a module"
        };
        Self {
            pattern: found.pattern,
            reason,
            files: found.files,
            submodules: found.submodules,
            modules: Vec::new(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DerivedFile {
    pub path: String,
    /// Why it's an input: `toolchain pin`, `lockfile`, or `named in a step`
    pub reason: &'static str,
}

impl DerivedFile {
    pub(super) fn new(path: String) -> Self {
        let reason = if TOOLCHAIN_PINS.contains(&path.as_str()) {
            "toolchain pin"
        } else if LOCKFILES.contains(&path.as_str()) {
            "lockfile"
        } else {
            "named in a step"
        };
        Self { path, reason }
    }
}

/// A job that the job `needs`. Its hash is part of the job's hash.
#[derive(Debug, Serialize)]
pub struct NeededJob {
    pub job: String,
    pub hash: String,
    /// It's in the job's `after`: hashed like a need, but the job consumes nothing from it, so a
    /// planned run may skip it while the job runs.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub after: bool,
}

/// Hashes `job_id`. `base_dir` is the project root, where patterns and step paths are looked up.
/// `modules_digest` is the digest of the job's module expansions that its generated CI config
/// passes (`--modules-digest`); without it, the digest this cigen computes is used. Either way
/// it goes into the hash, with a warning when the generated one differs. `matrix_entry` is the
/// job's matrix entry as JSON (`--matrix`), mixed into its hash; for a cigen `matrix:` job, the
/// job is hashed as that entry's instance runs it (see `matrix`). `pipeline` holds the pipeline
/// values each job uses, mixed into its own digest (see `pipeline`).
pub fn hash_job(
    config: &CigenConfig,
    job_id: &str,
    base_dir: &Path,
    files: &mut FileHasher,
    modules_digest: Option<&str>,
    matrix_entry: Option<&str>,
    pipeline: &PipelineValues,
) -> Result<JobHash> {
    pipeline.check_jobs(config)?;
    let Some(job) = config.jobs.get(job_id) else {
        return Err(unknown_job(config, job_id).into());
    };
    let cigen_matrix = job.matrix.is_some();
    let instance;
    let config = match matrix_entry {
        Some(entry) if job.matrix.is_some() => {
            instance = matrix::instance_config(config, job_id, entry)?;
            &instance
        }
        _ => config,
    };
    // A GitHub matrix entry fills in `${{ matrix.<key> }}` in the job's images.
    let github_entry = match matrix_entry {
        Some(entry) if !cigen_matrix => serde_json::from_str::<serde_json::Value>(entry)
            .ok()
            .and_then(|value| value.as_object().cloned()),
        _ => None,
    };
    // Forget what an earlier job resolved, so the record is this job's and its needs' alone.
    let _ = super::floating::take_resolved_rust_channels();
    let _ = super::floating::take_resolved_action_refs();
    let (digest, mut explained) = JobHasher::new(config, base_dir, files)
        .with_pipeline_values(pipeline)
        .with_github_matrix_entry(github_entry)
        .explain(job_id, modules_digest)?;
    explained.rust_channels = super::floating::take_resolved_rust_channels();
    explained.action_refs = super::floating::take_resolved_action_refs();
    explained.runs_matrix |= cigen_matrix;
    // A job of GitHub's own matrix: without an entry, it's hashed as one unit (what the planner
    // looks up and the gate records); an entry also writes that hash (`--unit-output`).
    let github_matrix = !cigen_matrix
        && job
            .github
            .as_ref()
            .is_some_and(|block| block.contains_key("strategy"));
    if github_matrix {
        let unit = hex::encode(matrix::unit_hash(&digest));
        explained.unit_hash = Some(unit.clone());
        if matrix_entry.is_none() {
            explained.hash = unit;
        }
    }
    if let Some(entry) = matrix_entry {
        explained.hash = hex::encode(matrix::with_matrix_entry(&digest, entry)?);
        explained.matrix_entry = Some(serde_json::from_str(entry)?);
    }
    Ok(explained)
}

pub(super) fn warn_on_stale_modules(job_id: &str, generated: &str, current: &str) {
    if generated == current {
        return;
    }
    let current = if current.is_empty() {
        "nothing"
    } else {
        current
    };
    let message = format!(
        "job `{job_id}`'s CI config was generated with modules digest {generated}, \
         but its modules now generate different steps (digest {current}). Regenerate the CI \
         config with the cigen version CI runs; until then the job runs the steps generated \
         before."
    );
    crate::report::warn(
        "stale_modules",
        message.clone(),
        format!("warning: {message}"),
    );
}

fn unknown_job(config: &CigenConfig, job_id: &str) -> ConfigError {
    let ids: Vec<&str> = config.jobs.keys().map(String::as_str).collect();
    let error = ConfigError::new(
        crate::config::ErrorCode::UnknownJob,
        format!("there's no job named `{job_id}`"),
    );
    match suggest::closest(job_id, &ids) {
        Some(close) => error.suggest(format!("did you mean `{close}`?")),
        None => error.suggest(format!("Jobs: {}.", ids.join(", "))),
    }
}
