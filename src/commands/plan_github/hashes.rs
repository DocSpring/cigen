//! `cigen plan --github-hashes`: each planned job's hash, as `cigen hash --job` gives the job
//! itself, from the `--github-job` flags that name them.
use super::super::hash::{ToHash, job_hashes};
use super::super::unplanned;
use super::GithubPlanArgs;
use super::outputs::handed;
use super::pairs::pairs;
use anyhow::{Result, bail};
use std::collections::BTreeMap;
use std::path::Path;

/// A `--github-job`: its name, config id, modules digest and definition digest.
type GithubJob = (String, String, Option<String>, Option<String>);

/// A [`GithubJob`] from `<name>[#<key>]:<id>[=<modules digest>][@<definition digest>]` (the key
/// is [`super::keys`]'s). Names and ids never hold `#`, `=` or `@`, and digests are hex.
pub(super) fn parse_job(job: &str) -> Result<GithubJob> {
    let (rest, definition) = match job.rsplit_once('@') {
        Some((rest, definition)) => (rest, Some(definition.to_string())),
        None => (job, None),
    };
    let (named, digest) = match rest.split_once('=') {
        Some((named, digest)) => (named, Some(digest.to_string())),
        None => (rest, None),
    };
    let (named, id) = match named.split_once(':') {
        Some((named, id)) => (named, id),
        None => (named, super::keys::split(named)?.0),
    };
    let (name, _) = super::keys::split(named)?;
    if name.is_empty() || id.is_empty() {
        bail!(
            "`--github-job {job}` should be `<name>:<config id>[=<modules digest>][@<definition \
             digest>]`"
        );
    }
    Ok((name.to_string(), id.to_string(), digest, definition))
}

pub(super) fn hashes(
    args: &GithubPlanArgs,
    runs_on: &[String],
    base_dir: &Path,
    config: Option<&Path>,
) -> Result<Vec<(String, String)>> {
    // As `job_hashes` does, from before the config loads: the config's own reads and every job's
    // come from the same listings. The checkout check (`checkout_guard`) runs its own git.
    let _snapshot = cigen::pathspec::Snapshot::begin();
    let jobs: Vec<GithubJob> = args
        .github_jobs
        .iter()
        .map(|job| parse_job(job))
        .collect::<Result<_>>()?;
    let mut entries: BTreeMap<String, String> = pairs(&args.github_matrix, "github-matrix")?
        .into_iter()
        .collect();
    let requests: Vec<ToHash> = jobs
        .iter()
        .map(|(name, id, digest, definition)| ToHash {
            config_id: id.clone(),
            modules_digest: digest.clone(),
            definition_digest: definition.clone(),
            matrix_entry: entries.remove(name),
            hosted_windows: args.github_windows_jobs.contains(name),
            placement: None,
        })
        .collect();
    if let Some(name) = entries.keys().next() {
        bail!("`--github-matrix {name}=...` names no `--github-job`");
    }
    if let Some(name) = args
        .github_windows_jobs
        .iter()
        .find(|windows| !jobs.iter().any(|(name, ..)| name == *windows))
    {
        bail!("`--github-windows-job {name}` names no `--github-job`");
    }
    // A checkout that isn't `$GITHUB_SHA` as committed would hash another tree than the jobs'.
    let checkout = cigen::checkout_guard::problem(base_dir).map(|problem| {
        (
            unplanned::Reason::CheckoutNotTheCommit,
            format!("{problem}; the planner planned no job, so every job runs"),
        )
    });
    if let Some((reason, warning)) = super::linux_only::refusal(base_dir).or(checkout) {
        println!("::warning title=cigen plan::{warning}");
        return Ok(jobs
            .into_iter()
            .map(|(name, ..)| (format!("hash_{name}"), unplanned::value(Some(reason))))
            .collect());
    }
    let runs_on = cigen::hashing::PipelineValues::default().with_runs_on(runs_on)?;
    let hashes: Vec<Option<Result<cigen::hashing::JobHash>>> = match job_hashes(
        base_dir,
        config,
        &requests,
        &runs_on,
        crate::commands::hash::Runs::Elsewhere,
    ) {
        Ok(hashes) if hashes.len() == jobs.len() => hashes.into_iter().map(Some).collect(),
        Ok(hashes) => bail!(
            "cigen plan hashed {} jobs of {}: this is a cigen bug, please report it",
            hashes.len(),
            jobs.len()
        ),
        Err(error) => {
            println!(
                "::warning title=cigen plan::the config didn't load, so every job runs: {error:#}"
            );
            jobs.iter().map(|_| None).collect::<Vec<_>>()
        }
    };
    let mut outputs = Vec::new();
    for ((name, id, ..), hash) in jobs.into_iter().zip(hashes) {
        let hash = match hash {
            Some(Ok(job_hash))
                if cigen::hashing::reads_untracked_elsewhere(&job_hash.used_once) =>
            {
                println!(
                    "::notice title=cigen plan::job `{id}` reads a file git doesn't track, so it hashes itself: {}",
                    job_hash.used_once.join("; ")
                );
                unplanned::value(Some(unplanned::Reason::ReadsUntracked))
            }
            Some(Ok(job_hash)) => {
                outputs.extend(handed(&name, &job_hash));
                job_hash.hash
            }
            Some(Err(error)) => {
                println!(
                    "::warning title=cigen plan::can't hash job `{id}`, so it runs: {error:#}"
                );
                unplanned::value(Some(unplanned::Reason::CantHash))
            }
            None => unplanned::value(Some(unplanned::Reason::ConfigDidntLoad)),
        };
        outputs.push((format!("hash_{name}"), hash));
    }
    Ok(outputs)
}
