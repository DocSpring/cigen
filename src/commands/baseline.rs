//! `cigen baseline`: in a CircleCI setup job, the keys of `changed_from_main:` jobs' baselines
//! (#836). A baseline says "at this commit on `main`, this job's hash was this", and is kept in
//! CircleCI's cache under a key of its own (`cigen-baseline-v1-…`), which no pass lookup reads.
//!
//! For each job it writes, under `--out`:
//!
//! - `keys/<job>`: what the job's baseline lookup's key is made from, `<merge base>:<hash>`,
//!   where the merge base is the checked-out commit's with `origin/main`. When that can't be
//!   known (a fork's pipeline, a tag's, a merge base git can't find, a hash `cigen plan` didn't
//!   work out), a value no baseline is saved under, so the lookup misses and the job runs.
//! - `save/<job>`: the key a push to `main` saves the job's baseline under,
//!   `<commit>:<hash>`, and `record/<job>`, the file it saves. Only a push to `main` writes
//!   `record/`: everywhere else the save finds nothing to save. A lookup that finds a baseline
//!   restores `record/<job>`, which `cigen flags --baselines` reads as a match.
//! - `main`, when the pipeline builds `main` itself, where every marked job is left out.
//!
//! With `--store-url` (a config's HTTP `pass_store`, #837), the store holds the baselines in place
//! of CircleCI's cache, and this command talks to it with the job's V3 OIDC token: a push to `main`
//! records each job's baseline, and a branch looks up its merge base's and writes `record/<job>`
//! for each one found. No token (a fork build), a refusal or any broken answer finds nothing, so
//! every job runs. The store itself refuses a baseline from any run but a push to the default
//! branch.

use anyhow::{Context, Result};
use cigen::commit_flags::baseline::Baselines;
use clap::Args;
use std::path::{Path, PathBuf};

/// The branch whose commits record baselines, as pass records name it (`passes::DEFAULT_BRANCH`).
const MAIN: &str = "main";

#[derive(Debug, Args)]
pub struct BaselineArgs {
    /// Where to write `keys/`, `save/`, `record/` and `main`
    #[arg(long = "out", value_name = "DIR")]
    pub out: PathBuf,

    /// Where `cigen plan --hash-dir` wrote each job's hash
    #[arg(long = "hash-dir", value_name = "DIR")]
    pub hash_dir: PathBuf,

    /// The checkout
    #[arg(long = "base-dir", default_value = ".")]
    pub base_dir: PathBuf,

    /// The branch the pipeline builds (empty for a tag's)
    #[arg(long = "branch", value_name = "BRANCH", default_value = "")]
    pub branch: String,

    /// The tag the pipeline builds (empty for none)
    #[arg(long = "tag", value_name = "TAG", default_value = "")]
    pub tag: String,

    /// The pipeline is scheduled, so it isn't a push and records no baseline
    #[arg(long = "scheduled")]
    pub scheduled: bool,

    /// The HTTP pass store that holds the baselines, in place of CircleCI's cache
    #[arg(long = "store-url", value_name = "URL")]
    pub store_url: Option<String>,

    /// The key generation (`pass_store.generation`), for `--store-url`
    #[arg(long = "generation", default_value_t = 0)]
    pub generation: u32,

    /// The `changed_from_main:` jobs with inputs, by generated name
    #[arg(value_name = "JOB")]
    pub jobs: Vec<String>,
}

pub fn baseline_command(args: BaselineArgs) -> Result<()> {
    let fork = super::flags::FORK_VARS
        .iter()
        .any(|var| std::env::var(var).is_ok_and(|value| !value.is_empty()));
    let on_main = args.branch == MAIN && args.tag.is_empty() && !fork;
    let push_to_main = on_main && !args.scheduled;
    // A value no baseline is saved under: this pipeline's own.
    let nowhere = format!(
        "none-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|time| time.as_nanos())
            .unwrap_or_default()
    );
    let head = git(&args.base_dir, &["rev-parse", "HEAD"]);
    let base = match on_main || fork || !args.tag.is_empty() || args.branch.is_empty() {
        true => None,
        false => merge_base(&args.base_dir),
    };
    match &base {
        Some(base) => println!("cigen baseline: the branch's merge base with {MAIN} is {base}"),
        None if on_main => println!("cigen baseline: the pipeline builds {MAIN} itself"),
        None => println!(
            "cigen baseline: no merge base with {MAIN} for this pipeline, so every `changed_from_main` job runs"
        ),
    }
    for dir in ["keys", "save", "record"] {
        let dir = args.out.join(dir);
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    for job in &args.jobs {
        let hash = std::fs::read_to_string(args.hash_dir.join(job))
            .ok()
            .map(|hash| hash.trim().to_string())
            // `cigen plan` failed for it (the setup job writes a value no pass has).
            .filter(|hash| !hash.is_empty() && !hash.starts_with("unplanned-"));
        let key = |commit: Option<&String>| match (commit, &hash) {
            (Some(commit), Some(hash)) => format!("{commit}:{hash}"),
            _ => nowhere.clone(),
        };
        write(&args.out.join("keys").join(job), &key(base.as_ref()))?;
        write(&args.out.join("save").join(job), &key(head.as_ref()))?;
        if push_to_main && head.is_some() && hash.is_some() {
            write(&args.out.join("record").join(job), "baseline\n")?;
        }
    }
    let marker = args.out.join("main");
    if on_main {
        write(&marker, "")?;
    }
    if let Some(url) = &args.store_url {
        // The cache's `record/` files mean nothing here: only what the store says counts.
        for job in &args.jobs {
            let _ = std::fs::remove_file(args.out.join("record").join(job));
        }
        let hashes: Vec<(&String, String)> = (args.jobs.iter())
            .filter_map(|job| {
                let hash = std::fs::read_to_string(args.hash_dir.join(job)).ok()?;
                Some((job, hash.trim().to_string()))
            })
            .collect();
        let commit = match push_to_main {
            true => head.as_ref(),
            false => base.as_ref(),
        };
        if let Some(commit) = commit.filter(|_| push_to_main || !on_main) {
            in_store(
                url,
                args.generation,
                push_to_main,
                commit,
                &hashes,
                &args.out,
            );
        }
    }
    Ok(())
}

/// Records each job's baseline at `commit` (a push to `main`), or looks each up and writes
/// `record/<job>` for those found. Every failure only warns: a missing baseline runs the job.
fn in_store(
    url: &str,
    generation: u32,
    record: bool,
    commit: &str,
    hashes: &[(&String, String)],
    out: &Path,
) {
    use cigen::store::{Auth, BaselineKey, CALL_TIMEOUT, HttpStore, Recorded, circleci_oidc_token};
    let keys: Vec<(&String, BaselineKey)> = (hashes.iter())
        .filter_map(|(job, hash)| {
            let key = BaselineKey::new(super::store_env::SCHEME, generation, job, commit, hash);
            Some((*job, key.ok()?))
        })
        .collect();
    if keys.is_empty() {
        return;
    }
    let token = match circleci_oidc_token(CALL_TIMEOUT) {
        Ok(token) => token,
        Err(error) => {
            println!(
                "cigen baseline: no OIDC token for the pass store ({error:#}), so every `changed_from_main` job runs"
            );
            return;
        }
    };
    let store = HttpStore::new(url, Auth::Token(token));
    if record {
        for (job, key) in &keys {
            match store.record_baseline(key, job) {
                Ok(Recorded::Yes) => println!("cigen baseline: recorded {job}'s baseline"),
                Ok(Recorded::No(why)) => {
                    println!("cigen baseline: {job}'s baseline wasn't recorded: {why}")
                }
                Err(error) => {
                    println!(
                        "WARNING: cigen baseline: recording {job}'s baseline failed: {error:#}"
                    )
                }
            }
        }
        return;
    }
    let asked: Vec<BaselineKey> = keys.iter().map(|(_, key)| key.clone()).collect();
    let found = match store.lookup_baselines(&asked) {
        Ok(found) => found,
        Err(error) => {
            println!(
                "WARNING: cigen baseline: the store's lookup failed ({error:#}), so every `changed_from_main` job runs"
            );
            return;
        }
    };
    for (job, key) in &keys {
        if found.contains(key)
            && let Err(error) = write(&out.join("record").join(job), "baseline\n")
        {
            println!("WARNING: cigen baseline: {error:#}");
        }
    }
}

/// What `--out` holds for `cigen flags --baselines`: whether the pipeline builds `main`, and the
/// jobs whose baseline was found. A missing directory is nothing found: every job runs.
pub fn found(dir: &Path) -> Result<Baselines> {
    let mut baselines = Baselines {
        on_main: dir.join("main").is_file(),
        ..Baselines::default()
    };
    if let Ok(entries) = std::fs::read_dir(dir.join("record")) {
        for entry in entries.flatten() {
            if entry.path().is_file()
                && let Ok(name) = entry.file_name().into_string()
            {
                baselines.matched.insert(name);
            }
        }
    }
    Ok(baselines)
}

/// The checked-out commit's merge base with `origin/main`, fetching `main` (and, in a shallow
/// clone, the history) when git can't find it. `None` when it still can't.
fn merge_base(dir: &Path) -> Option<String> {
    let remote = format!("refs/remotes/origin/{MAIN}");
    let find = || git(dir, &["merge-base", "HEAD", &remote]);
    if let Some(base) = find() {
        return Some(base);
    }
    let refspec = format!("+refs/heads/{MAIN}:{remote}");
    git(dir, &["fetch", "--quiet", "--no-tags", "origin", &refspec]);
    if let Some(base) = find() {
        return Some(base);
    }
    if git(dir, &["rev-parse", "--is-shallow-repository"]).as_deref() == Some("true") {
        git(
            dir,
            &[
                "fetch",
                "--quiet",
                "--no-tags",
                "--unshallow",
                "origin",
                &refspec,
            ],
        );
    }
    find()
}

/// `git <args>`'s output, trimmed, or `None` when it fails or prints nothing.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = cigen::git::command(dir).args(args).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success() && !text.is_empty()).then_some(text)
}

fn write(path: &Path, text: &str) -> Result<()> {
    std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}
