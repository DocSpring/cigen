use anyhow::{Context, Result, bail};
use cigen::hashing::{FileHasher, HashCache, JobHash, PipelineValues, hash_job};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use warnings::{
    Moved, expect_warning, planned_action_refs, planned_command_outputs, planned_node_releases,
    planned_release_warnings, planned_rust_channels,
};

mod stand_in;
pub use stand_in::{skip_actions_note, stand_in, stand_in_note, uses_skip_actions};
mod args;
mod batch;
mod export_env;
mod patterns;
mod warnings;

pub use args::HashArgs;
pub use batch::{Runs, ToHash, job_hashes};

/// Where a planned job finds its Rust channels when `--rust-channels` isn't given.
const RUST_CHANNELS_VAR: &str = "CIGEN_RUST_CHANNELS";
/// Where a planned job finds the commits its plan resolved its actions' refs to.
const ACTION_REFS_VAR: &str = "CIGEN_ACTION_REFS";
/// Where a planned job finds what its plan's run of each command input printed.
const COMMAND_OUTPUTS_VAR: &str = "CIGEN_COMMAND_OUTPUTS";

pub fn hash_command(args: HashArgs) -> Result<()> {
    // On GitHub Actions, a checkout that isn't `$GITHUB_SHA`'s makes each job run.
    cigen::checkout_guard::enable();
    if let Some(job_id) = args.job.as_deref() {
        let pipeline = args.pipeline.parse()?;
        let planned = planned_node_releases(args.node_releases.as_deref());
        let from_env = std::env::var(RUST_CHANNELS_VAR).ok();
        let channels = planned_rust_channels(args.rust_channels.as_deref().or(from_env.as_deref()));
        let refs = planned_action_refs(std::env::var(ACTION_REFS_VAR).ok().as_deref());
        let commands = planned_command_outputs(std::env::var(COMMAND_OUTPUTS_VAR).ok().as_deref());
        let job_hash = cigen::hashing::floating::with_planned_rust_channels(channels, || {
            cigen::hashing::floating::with_planned_action_refs(refs.clone(), || {
                cigen::hashing::floating::with_planned_node_releases(planned.clone(), || {
                    cigen::hashing::command::with_planned_command_outputs(commands, || {
                        job_hash(
                            &args.base_dir,
                            args.config.as_deref(),
                            args.cache_path.as_deref(),
                            job_id,
                            args.modules_digest.as_deref(),
                            args.definition_digest.as_deref(),
                            args.matrix.as_deref(),
                            args.placement.as_deref(),
                            &pipeline,
                        )
                    })
                })
            })
        })?;
        // A pin whose tag moved off it fails the hash: the job would run an image other than
        // the one its tag names (#952).
        let stale = cigen::hashing::floating::take_stale_pins();
        if !stale.is_empty() {
            bail!("{}", stale.join("\n"));
        }
        let job_hash = stand_in::with_skip_actions(job_hash, args.skip_actions.as_deref())?;
        if let Some(how) = args.export_env {
            export_env::export(how, &job_hash.command_env)?;
        }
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
            command: cigen::hashing::command::ran_a_command_itself(),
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
        patterns::hash_patterns(&args)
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

/// Loads the config and hashes `job_id`, as `cigen hash --job` and `cigen explain` do.
/// `base_dir` is the project root; the config is found there unless `config` names it.
#[allow(clippy::too_many_arguments)]
pub fn job_hash(
    base_dir: &Path,
    config: Option<&Path>,
    cache: Option<&Path>,
    job_id: &str,
    modules_digest: Option<&str>,
    definition_digest: Option<&str>,
    matrix_entry: Option<&str>,
    placement: Option<&str>,
    pipeline: &PipelineValues,
) -> Result<JobHash> {
    // Nothing writes the files or the index until the hash is done: each repository's listing
    // is read once for the config and the job, not once per path (`job_hashes` does the same).
    let _snapshot = cigen::pathspec::Snapshot::begin();
    let root = canonicalize_path(base_dir)?;
    let config_path = match config {
        Some(path) => resolve_path(&root, path),
        // As given, so errors name files the way the user wrote the directory.
        None => cigen::config::find(base_dir)?,
    };
    // The modules run in the project, wherever the config file is.
    let mut config = cigen::config::load_for_hashing(&config_path, &root)?;
    // A placed form is hashed as the job (#863), with its own definition.
    if let Some(placement) = placement {
        cigen::config::placements::place(&mut config, job_id, placement)?;
    }
    let mut file_hasher = file_hasher(&root, cache)?;
    let mut job_hash = hash_job(
        &config,
        job_id,
        &root,
        &mut file_hasher,
        modules_digest,
        definition_digest,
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
            .map(|reason| match reason {
                // The steps and words that set it off, as `generate` says (#430).
                // `explain` ends the reason with its own period.
                cigen::skip_flow::AlwaysRuns::UnplacedDirectory => {
                    cigen::orchestrator::unplaced_why(&config, job_id, provider)
                        .trim_end_matches('.')
                        .to_string()
                }
                reason => reason.to_string(),
            });
    }
    Ok(job_hash)
}

/// What `explain` says beside a job's inputs and doesn't hash: the lockfiles its modules would
/// read and the project doesn't have, each as a note. Loads the config as [`job_hash`] does.
pub fn lockfile_notes(
    base_dir: &Path,
    config: Option<&Path>,
    job_id: &str,
) -> Result<Vec<cigen::modules::lockfile_note::MissingLockfile>> {
    let (root, config_path) = config_path(base_dir, config)?;
    let config = cigen::config::load_for_hashing(&config_path, &root)?;
    // A job whose modules don't load has already failed to hash.
    Ok(cigen::modules::missing_lockfiles(&config, job_id, &root).unwrap_or_default())
}

/// The jobs that always run and make planned job `job_id` run on every commit, though it takes
/// nothing from them (`cigen::planning::forced_needs`). Empty when the config's workflows don't
/// load: hashing has said so already.
pub fn forced_by(base_dir: &Path, config: Option<&Path>, job_id: &str) -> Result<Vec<String>> {
    let (config, file, root) = load(base_dir, config)?;
    Ok(cigen::planning::forced_needs::forced_by(&config, &file, &root, job_id).unwrap_or_default())
}

/// The config at `config` (or found from `base_dir`), its path from the project's root, and
/// the root.
/// The project's root and its config's path: `config` if given, else the one found there.
pub(super) fn config_path(
    base_dir: &Path,
    config: Option<&Path>,
) -> Result<(std::path::PathBuf, std::path::PathBuf)> {
    let root = canonicalize_path(base_dir)?;
    let path = match config {
        Some(path) => resolve_path(&root, path),
        None => cigen::config::find(base_dir)?,
    };
    Ok((root, path))
}

pub(super) fn load(
    base_dir: &Path,
    config: Option<&Path>,
) -> Result<(cigen::schema::CigenConfig, String, std::path::PathBuf)> {
    let (root, config_path) = config_path(base_dir, config)?;
    let config = cigen::config::load_for_hashing(&config_path, &root)?;
    let file = config_path
        .strip_prefix(&root)
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| ".cigen".to_string());
    Ok((config, file, root))
}

/// Why a planned job runs on every commit all the same: jobs that always run need it.
pub fn forced_note(job: &str, forced_by: &[String]) -> String {
    if forced_by.is_empty() {
        return String::new();
    }
    let (runs, needs) = if forced_by.len() == 1 {
        ("runs", "needs")
    } else {
        ("run", "need")
    };
    format!(
        "\nPlanned, but it runs on every commit: {} always {runs} and {needs} `{job}` without taking \
         anything from it, and the planner runs every job a running job needs. `cigen validate` says \
         what to change.\n",
        cigen::planning::forced_needs::and_list(forced_by),
    )
}

pub(super) fn file_hasher(base_dir: &Path, cache: Option<&Path>) -> Result<FileHasher> {
    let cache = cache
        .map(|path| HashCache::load(&resolve_path(base_dir, path), base_dir))
        .transpose()?;
    Ok(FileHasher::new(cache))
}

/// Prints the digest, and writes it to `$GITHUB_OUTPUT` under `--output`'s name.
pub(super) fn emit(args: &HashArgs, digest: &str) -> Result<()> {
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
