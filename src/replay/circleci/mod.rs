//! `cigen replay` for a config that generates for CircleCI (#884). Each commit is replayed as a
//! push, by running the setup job's own steps on it, as functions in place of the commands:
//!
//! 1. generate the config (once for each config that loads differently), and read the setup
//!    job's `cigen plan` lines out of it ([`setup`]);
//! 2. hash every job with the "Hash jobs" line, with the push's pipeline values;
//! 3. read the commit flags as "Read commit flags" does, for the push's branch;
//! 4. write the passes found, as the setup job's cache lookups would restore them;
//! 5. plan with the "Plan jobs" line the push takes, and read which jobs the continued config
//!    runs ([`workflows`]).
//!
//! Steps 2 and 3 depend only on the commit, so they run for every commit first, in parallel,
//! one worktree per worker. Steps 4 and 5 then run in commit order, since the passes carry from
//! one commit to the next. The rules all live in the commands the setup job runs, which the
//! binary hands replay as [`CircleciCommands`]: replay copies none.
//!
//! A step that fails, or a line replay can't read, counts every job at that commit as ran, and
//! the report says how many commits that was. Every job runs in its default form (nothing is
//! placed), approvals count as approved, and every pipeline parameter has its default.

mod decide;
mod hash;
mod push;
mod setup;
mod setups;
mod words;
mod workflows;

use super::configs::{self, CommitConfig};
use super::history::Commit;
use super::model::{Outcome, PassStore};
use super::report::{CommitResult, HashError, JobTotals};
use super::worktree::Worktree;
use super::{INTERRUPTED, Options};
use crate::schema::CigenConfig;
use anyhow::{Context, Result, bail};
use decide::{decide, fail};
use hash::{Hashed, channels, hash_commit};
use push::Push;
use setup::SetupLines;
use setups::{Setup, Setups};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// The setup job's commands, run in this process: what `cigen generate`, `cigen plan` and
/// `cigen flags` do, without their progress lines. Each takes the arguments after the command's
/// name.
pub trait CircleciCommands: Send + Sync {
    /// `cigen generate --config <config> --base-dir <root> -o <out>`
    fn generate(&self, config: &Path, root: &Path, out: &Path) -> Result<()>;
    /// `cigen plan --hash-dir ...`: writes the hash files, and says what each job hashed
    fn hash(&self, args: &[String]) -> Result<Vec<HashedJob>>;
    /// `cigen flags ...`
    fn flags(&self, args: &[String]) -> Result<()>;
    /// `cigen plan --circleci-continue ...`
    fn plan(&self, args: &[String]) -> Result<()>;
}

/// What one job's hash at a commit rests on.
#[derive(Debug, Clone)]
pub struct HashedJob {
    pub name: String,
    /// Its hash, or why it couldn't be hashed (the job then runs)
    pub hash: Result<String, String>,
    /// The image tags and actions by tag or branch it uses, whose past digests replay can't know
    pub tags: Vec<String>,
    /// A value used once, which matches no pass: why the job always runs
    pub used_once: Option<String>,
}

/// What the replay found across the commits, for the report.
#[derive(Default)]
pub(super) struct Found {
    pub results: Vec<CommitResult>,
    pub jobs: BTreeMap<String, JobTotals>,
    pub trusted: BTreeMap<String, BTreeSet<String>>,
    pub image_jobs: BTreeMap<String, BTreeSet<String>>,
    /// Commits at which a step failed, with the first reason
    pub failed: usize,
    pub first_failure: Option<String>,
    pub interrupted: bool,
    pub floating_seen: Vec<String>,
}

const IMAGE_TAGS: &str = "it runs in an image by tag, whose digest at a past commit replay can't \
                          know (`--assume-fixed-images` for the upper bound)";
const UNHASHED: &str = "the setup job doesn't hash it (no `inputs`, or nothing to skip on)";
const SETUP_FAILED: &str = "a setup step failed at the commit, so every job ran";

/// Replays `commits` as pushes to `branch`, with `commands` for the setup job's steps.
pub(super) fn replay(
    options: &Options,
    commands: &dyn CircleciCommands,
    commits: &[Commit],
    branch: &str,
    store: &mut PassStore,
    progress: &mut super::progress::Progress,
) -> Result<Found> {
    let tmp = tempfile::Builder::new()
        .prefix("cigen-replay-circleci-")
        .tempdir()
        .context("creating a temporary directory for the replay")?;
    let setups = Setups {
        dir: tmp.path().join("setups"),
        entries: Mutex::new(Vec::new()),
    };
    let workers = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
        .min(commits.len())
        .max(1);
    // Created one at a time: `git worktree add` locks the repository's worktree list.
    let worktrees = (0..workers)
        .map(|_| Worktree::new(&options.repo, &commits[0].sha))
        .collect::<Result<Vec<_>>>()?;
    let next = AtomicUsize::new(0);
    let hashed: Mutex<BTreeMap<usize, Hashed>> = Mutex::new(BTreeMap::new());
    let done = AtomicUsize::new(0);
    let fatal: Mutex<Option<anyhow::Error>> = Mutex::new(None);
    let seen: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    std::thread::scope(|scope| {
        for worktree in &worktrees {
            scope.spawn(|| {
                // Floating toolchains resolve on this worker's own source: its caches are its own.
                let floating = channels(options);
                loop {
                    if INTERRUPTED.load(Ordering::SeqCst) || fatal.lock().unwrap().is_some() {
                        return;
                    }
                    let index = next.fetch_add(1, Ordering::SeqCst);
                    let Some(commit) = commits.get(index) else {
                        return;
                    };
                    let dir = tmp.path().join(format!("commit-{index}"));
                    let result = hash_commit(
                        options, commands, &setups, worktree, commit, branch, &dir, &floating,
                    );
                    if let Err(error) = super::channels::check(&floating) {
                        fatal.lock().unwrap().get_or_insert(error);
                        return;
                    }
                    match result {
                        Ok(found) => {
                            hashed.lock().unwrap().insert(index, found);
                        }
                        Err(error) => {
                            fatal.lock().unwrap().get_or_insert(error);
                            return;
                        }
                    }
                    let finished = done.fetch_add(1, Ordering::SeqCst) + 1;
                    if finished.is_multiple_of(10) && finished < commits.len() {
                        eprintln!("Hashed {finished} of {} commits", commits.len());
                    }
                    seen.lock().unwrap().extend(floating.seen());
                }
            });
        }
    });
    drop(worktrees);
    if let Some(error) = fatal.into_inner().unwrap() {
        return Err(error);
    }
    let mut hashed = hashed.into_inner().unwrap();
    let mut found = Found {
        floating_seen: seen.into_inner().unwrap().into_iter().collect(),
        ..Found::default()
    };
    let push = |setup: &Setup| Push {
        branch: branch.to_string(),
        parameters: setup.lines.parameter_defaults.clone(),
    };
    for (index, commit) in commits.iter().enumerate() {
        // Hashed in order up to the first commit a stop left out.
        let Some(at) = hashed.remove(&index) else {
            found.interrupted = true;
            break;
        };
        let mut result = CommitResult::new(commit);
        if at.no_config {
            result.no_config = true;
        } else if at.config_error.is_some() {
            result.config_error = at.config_error.clone();
        } else {
            let decided = decide(
                options,
                commands,
                &at,
                commit,
                store,
                &mut result,
                &mut found,
                &push,
            );
            if let Err(error) = decided {
                fail(&mut found, &mut result, &at, &push, error);
            }
            if let Some(setup) = &at.setup {
                super::trusted::note(&setup.config, &result, &mut found.trusted);
            }
        }
        progress.finished(index + 1, &result)?;
        found.results.push(result);
    }
    Ok(found)
}

pub(super) fn check_branch(branch: Option<&str>) -> Result<&str> {
    match branch {
        Some(branch) => Ok(branch),
        None => bail!(
            "replay can't tell which branch these commits were pushed to, which a CircleCI \
             pipeline's jobs depend on: end the range with a branch (`main`, `origin/main`)"
        ),
    }
}
