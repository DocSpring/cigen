use super::pipeline_args::PipelineValueArgs;
use anyhow::{Context, Result, bail};
use cigen::hashing::{FileHasher, HashCache, JobHash, PipelineValues, hash_job};
use clap::Args;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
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
    /// The hash the planner computed for this job. A different hash is a cigen bug: it prints a
    /// warning annotation and carries on with the hash it computed. Empty means no plan.
    #[arg(long = "expect", requires = "job")]
    pub expect: Option<String>,

    /// The Node releases the planner resolved this job's loose Node versions to, as JSON
    /// (`{"22": "v22.12.0"}`). The job hashes and installs those rather than a release published
    /// since. Empty means no plan.
    #[arg(long = "node-releases", requires = "job")]
    pub node_releases: Option<String>,
}

pub fn hash_command(args: HashArgs) -> Result<()> {
    if let Some(job_id) = args.job.as_deref() {
        let pipeline = args.pipeline.parse()?;
        let planned = planned_node_releases(args.node_releases.as_deref());
        let job_hash =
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
            })?;
        for warning in planned_release_warnings(&planned, &job_hash.node_releases) {
            println!("{warning}");
        }
        // A hash used once (a version cigen couldn't resolve, a file it can't hash) can't be
        // the plan's, and that's not a bug.
        let expect = args
            .expect
            .as_deref()
            .filter(|_| !cigen::hashing::floating::hashed_a_value_used_once());
        if let Some(warning) = expect_warning(job_id, expect, &job_hash.hash, &job_hash.image_tags)
        {
            println!("{warning}");
        }
        // Before the hash, which a step reads last: the release the job's `setup-node` installs.
        if args.output_name.is_some() {
            for (output, release) in &job_hash.release_outputs {
                write_github_output(output, release)?;
            }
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

/// `--node-releases`: a JSON object of loose version → release tag. Anything else is ignored
/// with a warning: the job resolves its versions itself, and its hash then differs from the
/// plan's only if a release was published since.
fn planned_node_releases(json: Option<&str>) -> BTreeMap<String, String> {
    let Some(json) = json.map(str::trim).filter(|json| !json.is_empty()) else {
        return BTreeMap::new();
    };
    serde_json::from_str(json).unwrap_or_else(|error| {
        println!(
            "::warning title=cigen hash::the planner's Node releases aren't valid JSON ({error}), so this job resolves its own"
        );
        BTreeMap::new()
    })
}

/// A warning for each planned release the job didn't hash: a version the job doesn't have, or a
/// tag its version doesn't take in (the job resolved that version itself).
fn planned_release_warnings(
    planned: &BTreeMap<String, String>,
    hashed: &BTreeMap<String, String>,
) -> Vec<String> {
    planned
        .iter()
        .filter_map(|(spec, tag)| match hashed.get(spec) {
            None => Some(format!(
                "::warning title=cigen hash::the planner's Node release for `{spec}` ({tag}) matches no loose Node version of this job"
            )),
            Some(release) if tag.trim_start_matches('v') != release => Some(format!(
                "::warning title=cigen hash::the planner's Node release for `{spec}` ({tag}) isn't a release `{spec}` takes in, so this job resolved it to v{release} itself"
            )),
            Some(_) => None,
        })
        .collect()
}

/// The `::warning::` annotation for a job whose hash differs from the planner's, if it does.
/// The job records under its own hash either way, so a planner bug can't record a wrong pass.
/// The warning for a hash that differs from the plan's. A job that runs in an image by tag
/// resolved its digest again, and the tag may have moved since the plan: that's no bug.
fn expect_warning(
    job_id: &str,
    expect: Option<&str>,
    hash: &str,
    image_tags: &[String],
) -> Option<String> {
    let expect = expect.filter(|expect| !expect.is_empty())?;
    (expect != hash).then(|| {
        let why = if image_tags.is_empty() {
            "This is a cigen bug: please report it.".to_string()
        } else {
            format!(
                "Its image tags ({}) may have moved to a new image since the plan; if none did, \
                 this is a cigen bug: please report it.",
                image_tags.join(", ")
            )
        };
        format!(
            "::warning title=cigen hash differs from the plan::job `{job_id}` hashed to {hash}, \
             but the planner computed {expect}. {why} The job ran, and records its pass under \
             {hash}."
        )
    })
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

/// Hashes several jobs with one config load and one file cache, for `cigen plan` (`--hash-dir`
/// and `--github-hashes`). Each job gets the hash `cigen hash --job` gives it with the same
/// arguments, in order; a job it can't hash gets its error, so the others still get theirs.
/// Instances of a cigen `matrix:` job share a config id and differ by their entry.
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
    // As `job_hash` loads it, so a planner's hash is the one `cigen hash --job` gives.
    let config = cigen::config::load_for(&config_path, &root)?;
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

#[cfg(test)]
mod tests {
    use super::{expect_warning, planned_release_warnings};

    #[test]
    fn a_planned_release_the_job_didnt_hash_warns() {
        let planned = [
            ("22".to_string(), "v21.0.0".to_string()),
            ("23".to_string(), "v23.1.0".to_string()),
            ("20".to_string(), "v20.18.1".to_string()),
        ]
        .into();
        let hashed = [
            ("22".to_string(), "22.12.0".to_string()),
            ("20".to_string(), "20.18.1".to_string()),
        ]
        .into();
        let warnings = planned_release_warnings(&planned, &hashed);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(
            warnings[0].contains("`22` (v21.0.0) isn't a release `22` takes in"),
            "{warnings:?}"
        );
        assert!(
            warnings[1].contains("`23` (v23.1.0) matches no loose Node version"),
            "{warnings:?}"
        );
    }

    #[test]
    fn only_a_different_planned_hash_warns() {
        assert_eq!(expect_warning("test", None, "abc", &[]), None);
        assert_eq!(
            expect_warning("test", Some(""), "abc", &[]),
            None,
            "no plan"
        );
        assert_eq!(expect_warning("test", Some("abc"), "abc", &[]), None);
        let warning = expect_warning("test", Some("def"), "abc", &[]).unwrap();
        assert!(warning.starts_with("::warning title="), "{warning}");
        assert!(warning.contains("job `test` hashed to abc"), "{warning}");
        assert!(warning.contains("planner computed def"), "{warning}");
        assert!(warning.contains("This is a cigen bug"), "{warning}");
    }

    #[test]
    fn a_job_in_an_image_tag_says_the_tag_may_have_moved() {
        let tags = ["rust:latest".to_string()];
        let warning = expect_warning("test", Some("def"), "abc", &tags).unwrap();
        assert!(
            warning.contains("Its image tags (rust:latest) may have moved"),
            "{warning}"
        );
        assert!(warning.contains("records its pass under abc"), "{warning}");
    }
}
