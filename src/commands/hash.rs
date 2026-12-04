use super::pipeline_args::PipelineValueArgs;
use anyhow::{Context, Result, bail};
use cigen::hashing::{FileHasher, HashCache, JobHash, PipelineValues, hash_job};
use clap::Args;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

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
}

pub fn hash_command(args: HashArgs) -> Result<()> {
    if let Some(job_id) = args.job.as_deref() {
        let job_hash = job_hash(
            &args.base_dir,
            args.config.as_deref(),
            args.cache_path.as_deref(),
            job_id,
            args.modules_digest.as_deref(),
            args.matrix.as_deref(),
            &args.pipeline.parse()?,
        )?;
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

fn hash_patterns(args: &HashArgs) -> Result<()> {
    let base_dir = canonicalize_path(&args.base_dir)?;

    let files = collect_files(&base_dir, &args.patterns)?;
    let mut file_hasher = file_hasher(&base_dir, args.cache_path.as_deref())?;
    let mut aggregate = Sha256::new();

    for rel in &files {
        let file_hash = file_hasher.hash_file(&base_dir.join(rel), rel)?;
        aggregate.update(rel.to_string_lossy().as_bytes());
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
    let config = cigen::config::load_for(&config_path, &root)?;
    let mut file_hasher = file_hasher(&root, cache)?;
    let job_hash = hash_job(
        &config,
        job_id,
        &root,
        &mut file_hasher,
        modules_digest,
        matrix_entry,
        pipeline,
    )?;
    file_hasher.save()?;
    Ok(job_hash)
}

fn file_hasher(base_dir: &Path, cache: Option<&Path>) -> Result<FileHasher> {
    let cache = cache
        .map(|path| HashCache::load(&resolve_path(base_dir, path)))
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

fn canonicalize_path(path: &Path) -> Result<PathBuf> {
    fs::canonicalize(path).with_context(|| format!("Failed to resolve path {}", path.display()))
}

fn resolve_path(base_dir: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base_dir.join(path)
    }
}

fn collect_files(base_dir: &Path, patterns: &[String]) -> Result<Vec<PathBuf>> {
    let mut unique = BTreeSet::new();
    for pattern in patterns {
        unique.extend(cigen::pathspec::list_files(base_dir, pattern)?);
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

/// A job for `job_hashes`: its config id, the modules digest its generated hash step passes,
/// and, for one instance of a cigen `matrix:` job, its entry as JSON (`--matrix`).
pub struct ToHash {
    pub config_id: String,
    pub modules_digest: Option<String>,
    pub matrix_entry: Option<String>,
}

/// Hashes several jobs with one config load and one file cache, for `cigen plan --hash-dir`.
/// Each job gets the hash `cigen hash --job` gives it with the same arguments, in order; a job
/// it can't hash gets its error, so the others still get theirs.
pub fn job_hashes(
    base_dir: &Path,
    config: Option<&Path>,
    jobs: &[ToHash],
    pipeline: &PipelineValues,
) -> Result<Vec<Result<JobHash>>> {
    let root = canonicalize_path(base_dir)?;
    let config_path = match config {
        Some(path) => resolve_path(&root, path),
        None => cigen::config::find(base_dir)?,
    };
    let config = cigen::config::load(&config_path)?;
    let mut file_hasher = FileHasher::new(None);
    Ok(jobs
        .iter()
        .map(|job| {
            hash_job(
                &config,
                &job.config_id,
                &root,
                &mut file_hasher,
                job.modules_digest.as_deref(),
                job.matrix_entry.as_deref(),
                pipeline,
            )
        })
        .collect())
}
