//! Hashing several jobs at once, for `cigen plan`.

use super::{canonicalize_path, resolve_path};
use anyhow::Result;
use cigen::hashing::{FileHasher, JobHash, PipelineValues, hash_job};
use std::path::Path;

/// A job for `job_hashes`: its config id, the modules and definition digests its generated hash
/// step passes, and, for one instance of a cigen `matrix:` job, its entry as JSON (`--matrix`).
pub struct ToHash {
    pub config_id: String,
    pub modules_digest: Option<String>,
    pub definition_digest: Option<String>,
    pub matrix_entry: Option<String>,
    /// The job runs on a GitHub-hosted Windows runner: it hashes with that runner's checkout
    /// settings (`FileHasher::for_hosted_windows`), as its own run does.
    pub hosted_windows: bool,
    /// The placement whose form of the job to hash (`cigen hash --placement`, #863)
    pub placement: Option<String>,
}

/// Where the jobs [`job_hashes`] hashes run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runs {
    /// On other runners, as a planner's do: a file git doesn't track hashes as a value used
    /// once ([`FileHasher::for_another_runner`]).
    Elsewhere,
    /// Here, as `cigen plan local` previews them.
    Here,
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
    runs: Runs,
) -> Result<Vec<Result<JobHash>>> {
    // Nothing writes the files or the index while the jobs hash: each repository's listing (what
    // it tracks, its submodules, its top level) is read once for the config and every job, not
    // once per path.
    let _snapshot = cigen::pathspec::Snapshot::begin();
    let root = canonicalize_path(base_dir)?;
    let config_path = match config {
        Some(path) => resolve_path(&root, path),
        None => cigen::config::find(base_dir)?,
    };
    // As `job_hash` loads it, so a planner's hash is the one `cigen hash --job` gives.
    let config = cigen::config::load_for_hashing(&config_path, &root)?;
    // Every action the jobs use from another repository, looked up at once (#853).
    let mut steps = Vec::new();
    for job in (jobs.iter()).filter_map(|job| config.jobs.get(&job.config_id)) {
        steps.extend(serde_json::to_value(&job.steps));
        for form in job.placements.values() {
            steps.extend(serde_json::to_value(&form.steps));
        }
    }
    for command in config.commands.values() {
        steps.extend(serde_json::to_value(&command.steps));
    }
    cigen::hashing::floating::prefetch_steps(&steps);
    let mut file_hasher = FileHasher::new(None);
    // A file's digest holds the checkout's settings, so Windows jobs share their own cache.
    let mut windows_hasher = FileHasher::for_hosted_windows();
    // A planner's jobs run on other runners (STATUS known problem 72).
    if runs == Runs::Elsewhere {
        file_hasher = file_hasher.for_another_runner();
        windows_hasher = windows_hasher.for_another_runner();
    }
    Ok(jobs
        .iter()
        .map(|job| {
            // A placed job hashes as its form, in a copy of the config with the job placed.
            let placed = match &job.placement {
                Some(placement) => {
                    let mut placed = config.clone();
                    cigen::config::placements::place(&mut placed, &job.config_id, placement)?;
                    Some(placed)
                }
                None => None,
            };
            let hashed = hash_job(
                placed.as_ref().unwrap_or(&config),
                &job.config_id,
                &root,
                if job.hosted_windows {
                    &mut windows_hasher
                } else {
                    &mut file_hasher
                },
                job.modules_digest.as_deref(),
                job.definition_digest.as_deref(),
                job.matrix_entry.as_deref(),
                pipeline,
            )?;
            // A pin whose tag moved off it is this job's error: the job runs, and its own hash
            // step fails with the same message.
            let stale = cigen::hashing::floating::take_stale_pins();
            if !stale.is_empty() {
                anyhow::bail!("{}", stale.join("\n"));
            }
            Ok(hashed)
        })
        .collect())
}
