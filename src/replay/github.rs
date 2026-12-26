//! Replaying a GitHub config in two passes (#885), as the CircleCI replay does (#884). Each
//! commit's hashes depend only on that commit, so workers hash commits in parallel, one worktree
//! each: the commit's config, every run's hash and the GitHub jobs it generates. The pass store
//! carries from one commit to the next, so this thread decides each commit in order as its
//! hashes arrive. Workers run at most [`AHEAD`] commits per worker beyond the last one decided,
//! so a long replay holds only a few commits' generated jobs at a time.

use super::configs::{self, CommitConfig};
use super::hasher::{Generated, Hashes};
use super::history::Commit;
use super::report::{CommitResult, Interrupted};
use super::worktree::Worktree;
use super::{INTERRUPTED, Options, channels, commit, progress, trusted};
use crate::hashing::floating::ReplayChannels;
use crate::schema::CigenConfig;
use anyhow::Result;
use commit::State;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// How many commits per worker the hashing may run ahead of the decisions.
const AHEAD: usize = 4;

/// What the first pass found at one commit.
enum Hashed {
    NoConfig,
    ConfigError(String),
    NoGithub,
    Loaded {
        config: Box<CigenConfig>,
        /// Why the config's modules don't fit the commit: every job runs
        module_error: Option<String>,
        hashes: Hashes,
        generated: Generated,
    },
}

/// What the replay found across the commits.
pub(super) struct Replayed {
    pub state: State,
    pub results: Vec<CommitResult>,
    pub trusted: BTreeMap<String, BTreeSet<String>>,
    pub interrupted: Option<Interrupted>,
    /// The floating toolchains the commits use
    pub floating_seen: Vec<String>,
}

/// The commits the workers hashed, by index, and how far the decisions have got.
#[derive(Default)]
struct Queue {
    hashed: BTreeMap<usize, Result<Hashed>>,
    decided: usize,
    stop: bool,
}

/// Replays `commits` as pushes to `branch`. `checked` is the config `--config` names, checked.
pub(super) fn replay(
    options: &Options,
    commits: &[Commit],
    checked: Option<&CigenConfig>,
    branch: Option<&str>,
) -> Result<Replayed> {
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
    let queue = Mutex::new(Queue::default());
    let changed = Condvar::new();
    let seen: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let mut state = State::new(
        options.expiry.days(super::GITHUB_EXPIRY_DAYS),
        options.resolve_channels && !options.assume_fixed_images,
    );
    let decided = std::thread::scope(|scope| {
        for worktree in &worktrees {
            scope.spawn(|| {
                // Floating toolchains resolve on this worker's own source: its caches are its own.
                let floating = Rc::new(channels(options));
                loop {
                    let index = next.fetch_add(1, Ordering::SeqCst);
                    if index >= commits.len() || !wait_turn(index, workers, &queue, &changed) {
                        return;
                    }
                    let commit = &commits[index];
                    let found = hash(options, checked, branch, worktree, commit, &floating);
                    seen.lock().unwrap().extend(floating.seen());
                    queue.lock().unwrap().hashed.insert(index, found);
                    changed.notify_all();
                }
            });
        }
        let decided = decide(options, commits, branch, &mut state, &queue, &changed);
        queue.lock().unwrap().stop = true;
        changed.notify_all();
        decided
    });
    drop(worktrees);
    let (results, trusted, interrupted) = decided?;
    Ok(Replayed {
        state,
        results,
        trusted,
        interrupted,
        floating_seen: seen.into_inner().unwrap().into_iter().collect(),
    })
}

fn channels(options: &Options) -> ReplayChannels {
    let floating = if options.assume_fixed_images {
        ReplayChannels::assuming_fixed_images()
    } else {
        ReplayChannels::default()
    };
    if options.assume_fixed_commands {
        floating.assuming_fixed_commands()
    } else {
        floating
    }
}

/// Waits until commit `index` is within reach of the decisions. False when the replay stopped.
fn wait_turn(index: usize, workers: usize, queue: &Mutex<Queue>, changed: &Condvar) -> bool {
    let mut guard = queue.lock().unwrap();
    loop {
        if guard.stop || INTERRUPTED.load(Ordering::SeqCst) {
            return false;
        }
        if index < guard.decided + workers * AHEAD {
            return true;
        }
        // Ctrl-C notifies no one: look again now and then.
        guard = changed
            .wait_timeout(guard, Duration::from_millis(200))
            .unwrap()
            .0;
    }
}

/// The first pass at one commit: its config, and with one that generates for GitHub, every run's
/// hash and the GitHub jobs it generates.
fn hash(
    options: &Options,
    checked: Option<&CigenConfig>,
    branch: Option<&str>,
    worktree: &Worktree,
    commit: &Commit,
    floating: &Rc<ReplayChannels>,
) -> Result<Hashed> {
    worktree.checkout(&commit.sha)?;
    // The checkout stays put until the next one, so git's listings are read once for loading
    // its config and hashing every job and matrix instance (#360), and never reused for
    // another commit.
    let _snapshot = crate::pathspec::Snapshot::begin();
    // With `--config`, a commit its modules don't fit (no `Cargo.toml` yet) still runs CI: the
    // hash step fails there, so every job runs. The config as checked stands in.
    let mut module_error = None;
    let loaded = match (&options.config, checked) {
        (Some(path), Some(checked)) => match configs::fixed(path, worktree.path()) {
            CommitConfig::Broken(error) => {
                module_error = Some(error);
                CommitConfig::Loaded(Box::new(checked.clone()))
            }
            loaded => loaded,
        },
        _ => configs::own(worktree.path())?,
    };
    let config = match loaded {
        CommitConfig::Loaded(config) => config,
        CommitConfig::Missing => return Ok(Hashed::NoConfig),
        CommitConfig::Broken(error) => return Ok(Hashed::ConfigError(error)),
    };
    if !config.providers.iter().any(|provider| provider == "github") {
        return Ok(Hashed::NoGithub);
    }
    let hashable = module_error.is_none();
    let source = channels::source(options.resolve_channels, floating, commit.time);
    let root = worktree.path();
    let (hashes, generated) = crate::hashing::floating::with_source(source, || {
        let hashes =
            commit::hash_commit(&config, root, commit, &options.workflows, branch, hashable);
        let generated = crate::planning::local::github_workflows(&config, "cigen.yml", root)
            .map_err(|error| format!("{error:#}"));
        (hashes, generated)
    });
    channels::check(floating)?;
    Ok(Hashed::Loaded {
        config,
        module_error,
        hashes,
        generated,
    })
}

type Decided = (
    Vec<CommitResult>,
    BTreeMap<String, BTreeSet<String>>,
    Option<Interrupted>,
);

/// The second pass: each commit decided in order, as soon as the first pass has hashed it.
fn decide(
    options: &Options,
    commits: &[Commit],
    branch: Option<&str>,
    state: &mut State,
    queue: &Mutex<Queue>,
    changed: &Condvar,
) -> Result<Decided> {
    let mut results = Vec::with_capacity(commits.len());
    let mut trusted = BTreeMap::new();
    let mut progress = progress::Progress::new(commits.len(), options.records.as_deref())?;
    let mut interrupted = None;
    for (index, commit) in commits.iter().enumerate() {
        // The commit before this one is finished, however it ended.
        if let Some(last) = results.last() {
            progress.finished(index, last)?;
        }
        let Some(found) = next_hashed(index, queue, changed) else {
            interrupted = Some(Interrupted {
                after: index,
                of: commits.len(),
            });
            break;
        };
        {
            let mut guard = queue.lock().unwrap();
            guard.decided = index + 1;
        }
        changed.notify_all();
        let result = match found? {
            Hashed::NoConfig => CommitResult {
                no_config: true,
                ..CommitResult::new(commit)
            },
            Hashed::ConfigError(error) => CommitResult {
                config_error: Some(error),
                ..CommitResult::new(commit)
            },
            Hashed::NoGithub => CommitResult {
                no_github: true,
                ..CommitResult::new(commit)
            },
            Hashed::Loaded {
                config,
                module_error,
                hashes,
                generated,
            } => {
                let mut result = commit::replay_commit(
                    &config,
                    commit,
                    &options.workflows,
                    branch,
                    module_error.is_none(),
                    state,
                    &hashes,
                    &generated,
                );
                trusted::note(&config, &result, &mut trusted);
                result.module_error = module_error;
                result
            }
        };
        results.push(result);
    }
    if interrupted.is_none()
        && let Some(last) = results.last()
    {
        progress.finished(results.len(), last)?;
    }
    Ok((results, trusted, interrupted))
}

/// Commit `index`'s first pass, once a worker has it. None when the replay was stopped (Ctrl-C)
/// before it: the replay reports the commits before it.
fn next_hashed(index: usize, queue: &Mutex<Queue>, changed: &Condvar) -> Option<Result<Hashed>> {
    let mut guard = queue.lock().unwrap();
    loop {
        // A stop leaves out every commit not yet decided, as the one-pass replay did.
        if INTERRUPTED.load(Ordering::SeqCst) {
            return None;
        }
        if let Some(found) = guard.hashed.remove(&index) {
            return Some(found);
        }
        guard = changed
            .wait_timeout(guard, Duration::from_millis(200))
            .unwrap()
            .0;
    }
}
