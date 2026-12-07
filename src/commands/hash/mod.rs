use super::pipeline_args::PipelineValueArgs;
use anyhow::{Context, Result, bail};
use cigen::hashing::{FileHasher, HashCache, JobHash, PipelineValues, hash_job};
use clap::Args;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use warnings::{
    Moved, expect_warning, planned_action_refs, planned_node_releases, planned_release_warnings,
    planned_rust_channels,
};

mod batch;
mod warnings;

pub use batch::{ToHash, job_hashes};

/// Arguments for the `cigen hash` subcommand.
#[derive(Debug, Args)]
pub struct HashArgs {
    /// Glob patterns to include when computing the hash (relative to --base-dir)
    #[arg(short = 'p', long = "pattern")]
    pub patterns: Vec<String>,

    /// Optional job identifier to hash using the loaded cigen config
    #[arg(long = "job")]
    pub job: Option<String>,

    /// The config: a cigen.yml file or a .cigen/ directory (found in --base-dir by default)
    #[arg(long = "config")]
    pub config: Option<PathBuf>,

    /// Optional name for the output value (written to $GITHUB_OUTPUT when set)
    #[arg(long = "output")]
    pub output_name: Option<String>,

    /// Base directory the patterns are evaluated relative to (defaults to current dir)
    #[arg(long = "base-dir", default_value = ".")]
    pub base_dir: PathBuf,

    /// Optional cache file path to persist per-file hashes
    #[arg(long = "cache")]
    pub cache_path: Option<PathBuf>,

    /// The digest of the job's module expansions when its CI config was generated. It goes
    /// into the hash, so the hash covers the steps that config runs.
    #[arg(long = "modules-digest", requires = "job")]
    pub modules_digest: Option<String>,

    /// The job's matrix entry as JSON, for a job that runs a matrix: GitHub's own
    /// (`${{ toJSON(matrix) }}`) or a cigen `matrix:`, whose job is then hashed as that entry's
    /// instance runs it. It goes into the hash, so each entry has its own hash and pass marker.
    #[arg(long = "matrix", requires = "job")]
    pub matrix: Option<String>,

    #[command(flatten)]
    pub pipeline: PipelineValueArgs,
    /// The hash the planner computed for this job. If this job's hash differs, it prints a
    /// warning annotation (naming the reason when it knows one, such as a moved image tag) and
    /// carries on with the hash it computed. Empty means no plan.
    #[arg(long = "expect", requires = "job")]
    pub expect: Option<String>,

    /// For an entry of GitHub's own matrix (`--matrix`): write the job's hash without the entry
    /// to this step output. The planner looks a matrix job up, and the gate records it, under
    /// that hash, as one unit.
    #[arg(long = "unit-output", value_name = "NAME", requires = "matrix")]
    pub unit_output: Option<String>,

    /// As `--expect`, for the hash `--unit-output` writes: the planner hashes a matrix job
    /// without an entry.
    #[arg(
        long = "expect-unit",
        requires = "unit_output",
        conflicts_with = "expect"
    )]
    pub expect_unit: Option<String>,

    /// The Node releases the planner resolved this job's loose Node versions to, as JSON
    /// (`{"22": "v22.12.0"}`). The job hashes and installs those rather than a release published
    /// since. Empty means no plan.
    #[arg(long = "node-releases", requires = "job")]
    pub node_releases: Option<String>,

    /// The checksums the planner resolved this job's Rust channels to, as JSON
    /// (`{"stable": "<sha256>"}`). The job hashes those rather than fetching the channels, so
    /// only the plan needs to reach the dist server. Empty means no plan. Without it, `--job`
    /// reads `CIGEN_RUST_CHANNELS`.
    #[arg(long = "rust-channels", requires = "job")]
    pub rust_channels: Option<String>,

    /// Write the checksum each of the job's own Rust channels resolved to here, as JSON, for
    /// `cigen check-toolchains` to compare with the toolchains the job installs
    #[arg(long = "toolchains", value_name = "FILE", requires = "job")]
    pub toolchains: Option<PathBuf>,
}

/// Where a planned job finds its Rust channels when `--rust-channels` isn't given.
const RUST_CHANNELS_VAR: &str = "CIGEN_RUST_CHANNELS";
/// Where a planned job finds the commits its plan resolved its actions' refs to.
const ACTION_REFS_VAR: &str = "CIGEN_ACTION_REFS";

pub fn hash_command(args: HashArgs) -> Result<()> {
    // On GitHub Actions, a checkout that isn't `$GITHUB_SHA`'s makes each job run.
    cigen::checkout_guard::enable();
    if let Some(job_id) = args.job.as_deref() {
        let pipeline = args.pipeline.parse()?;
        let planned = planned_node_releases(args.node_releases.as_deref());
        let from_env = std::env::var(RUST_CHANNELS_VAR).ok();
        let channels = planned_rust_channels(args.rust_channels.as_deref().or(from_env.as_deref()));
        let refs = planned_action_refs(std::env::var(ACTION_REFS_VAR).ok().as_deref());
        let job_hash = cigen::hashing::floating::with_planned_rust_channels(channels, || {
            cigen::hashing::floating::with_planned_action_refs(refs.clone(), || {
                cigen::hashing::floating::with_planned_node_releases(planned.clone(), || {
                    job_hash(
                        &args.base_dir,
                        args.config.as_deref(),
                        args.cache_path.as_deref(),
                        job_id,
                        args.modules_digest.as_deref(),
                        args.matrix.as_deref(),
                        &pipeline,
                    )
                })
            })
        })?;
        if let Some(path) = &args.toolchains {
            // The refs it hashed from its plan, checked again now that the runner has
            // downloaded the job's actions: one that moved since keeps the job from recording.
            let from_plan: std::collections::BTreeMap<String, String> = refs
                .into_iter()
                .filter(|(key, commit)| job_hash.action_refs.get(key) == Some(commit))
                .collect();
            let moved = cigen::hashing::floating::moved_since_plan(&from_plan);
            write_toolchains(path, &job_hash.hash, &job_hash.own_rust_channels, moved)?;
        }
        for warning in planned_release_warnings(&planned, &job_hash.node_releases) {
            println!("{warning}");
        }
        // A hash used once (a version cigen couldn't resolve, a file it can't hash) can't be
        // the plan's, and that's not a bug.
        let unit_hash = match (&args.unit_output, &job_hash.unit_hash) {
            (Some(_), None) => bail!(
                "`--unit-output` is for an entry of GitHub's own matrix; job `{job_id}` runs a cigen `matrix:`"
            ),
            (_, unit) => unit.clone(),
        };
        let (expect, compared) = match (&args.expect_unit, &unit_hash) {
            (Some(expect), Some(unit)) => (Some(expect.as_str()), unit.as_str()),
            _ => (args.expect.as_deref(), job_hash.hash.as_str()),
        };
        let expect = expect.filter(|_| !cigen::hashing::floating::hashed_a_value_used_once());
        let moved = Moved {
            image_tags: &job_hash.image_tags,
            rust_channel: cigen::hashing::floating::resolved_a_rust_channel_itself(),
            action_ref: cigen::hashing::floating::resolved_an_action_ref_itself(),
        };
        if let Some(warning) = expect_warning(job_id, expect, compared, &moved) {
            println!("{warning}");
        }
        // Before the hash, which a step reads last: the release the job's `setup-node` installs.
        if args.output_name.is_some() {
            for (output, release) in &job_hash.release_outputs {
                write_github_output(output, release)?;
            }
        }
        if let (Some(name), Some(unit)) = (&args.unit_output, &unit_hash) {
            write_github_output(name, unit)?;
        }
        emit(&args, &job_hash.hash)
    } else {
        if args.patterns.is_empty() {
            bail!(
                "No patterns provided. Use --pattern for file hashing or --job to hash a config job."
            );
        }
        hash_patterns(&args)
    }
}

/// Writes the job's own Rust channels and their checksums to `path` as JSON (`{}` for none),
/// with why it mustn't record (`actions_moved`), replacing what an earlier run left there.
fn write_toolchains(
    path: &Path,
    hash: &str,
    channels: &std::collections::BTreeMap<String, String>,
    actions_moved: Vec<String>,
) -> Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let json = serde_json::to_string(&super::check_toolchains::Toolchains {
        hash: hash.to_string(),
        toolchains: channels.clone(),
        actions_moved,
    })
    .expect("strings serialize");
    fs::write(path, json).with_context(|| format!("writing {}", path.display()))
}

fn hash_patterns(args: &HashArgs) -> Result<()> {
    let base_dir = canonicalize_path(&args.base_dir)?;

    let files = collect_files(&base_dir, &args.patterns)?;
    let mut file_hasher = file_hasher(&base_dir, args.cache_path.as_deref())?;
    let mut aggregate = Sha256::new();

    for rel in &files {
        let file_hash = file_hasher.hash_file(&base_dir.join(rel), rel)?;
        aggregate.update(cigen::pathspec::slash(rel).as_bytes());
        aggregate.update([0u8]);
        aggregate.update(&file_hash);
    }

    let digest = if files.is_empty() {
        "empty".to_string()
    } else {
        hex::encode(aggregate.finalize())
    };
    file_hasher.save()?;
    emit(args, &digest)
}

/// Loads the config and hashes `job_id`, as `cigen hash --job` and `cigen explain` do.
/// `base_dir` is the project root; the config is found there unless `config` names it.
pub fn job_hash(
    base_dir: &Path,
    config: Option<&Path>,
    cache: Option<&Path>,
    job_id: &str,
    modules_digest: Option<&str>,
    matrix_entry: Option<&str>,
    pipeline: &PipelineValues,
) -> Result<JobHash> {
    let root = canonicalize_path(base_dir)?;
    let config_path = match config {
        Some(path) => resolve_path(&root, path),
        // As given, so errors name files the way the user wrote the directory.
        None => cigen::config::find(base_dir)?,
    };
    // The modules run in the project, wherever the config file is.
    let config = cigen::config::load_for_hashing(&config_path, &root)?;
    let mut file_hasher = file_hasher(&root, cache)?;
    let mut job_hash = hash_job(
        &config,
        job_id,
        &root,
        &mut file_hasher,
        modules_digest,
        matrix_entry,
        pipeline,
    )?;
    file_hasher.save()?;
    if let Some(job) = config.jobs.get(job_id) {
        job_hash.templates = job.template_origins.clone();
    }
    if let Some(provider) = config.providers.first() {
        job_hash.always_runs = cigen::skip_flow::skip_flow(&config, job_id, provider)
            .err()
            .filter(|reason| *reason != cigen::skip_flow::AlwaysRuns::NoInputs)
            .map(|reason| reason.to_string());
    }
    Ok(job_hash)
}

fn file_hasher(base_dir: &Path, cache: Option<&Path>) -> Result<FileHasher> {
    let cache = cache
        .map(|path| HashCache::load(&resolve_path(base_dir, path), base_dir))
        .transpose()?;
    Ok(FileHasher::new(cache))
}

/// Prints the digest, and writes it to `$GITHUB_OUTPUT` under `--output`'s name.
fn emit(args: &HashArgs, digest: &str) -> Result<()> {
    if let Some(name) = &args.output_name {
        write_github_output(name, digest)?;
    }
    println!("{digest}");
    Ok(())
}

pub(super) fn canonicalize_path(path: &Path) -> Result<PathBuf> {
    fs::canonicalize(path).with_context(|| format!("Failed to resolve path {}", path.display()))
}

pub(super) fn resolve_path(base_dir: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base_dir.join(path)
    }
}

fn collect_files(base_dir: &Path, patterns: &[String]) -> Result<Vec<PathBuf>> {
    let mut unique = BTreeSet::new();
    let mut empty = false;
    for pattern in patterns {
        let files = cigen::pathspec::list_inputs(base_dir, pattern)?;
        empty |= files.is_empty();
        unique.extend(files);
    }
    // A pattern that matched nothing may name a file in another case (#301), judged with the
    // other patterns, as a job's inputs are.
    if empty {
        cigen::pathspec::CaseCheck::new(base_dir)?.check(patterns)?;
    }
    Ok(unique.into_iter().collect())
}

fn write_github_output(name: &str, value: &str) -> Result<()> {
    if let Ok(path) = std::env::var("GITHUB_OUTPUT") {
        let mut file = File::options()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("Failed to open $GITHUB_OUTPUT file {}", path))?;
        writeln!(file, "{name}={value}")?;
    } else {
        println!("{name}={value}");
    }
    Ok(())
}
