//! `cigen replay`: estimates how many job runs cigen would have skipped over a project's git
//! history, with no CI involved. Each commit is checked out in a temporary worktree and every
//! job is hashed exactly as `cigen hash --job` hashes it in CI (`crate::hashing`). Only what
//! generated CI could skip counts: GitHub workflows that run on every push to the branch
//! (`triggers`), and jobs with a skip flow (`crate::skip_flow`). The skip model is in `model`.
//! A config that generates for CircleCI and not GitHub is replayed by running its setup job's own
//! steps on each commit (`circleci`).

mod channels;
mod circleci;
mod commit;
mod configs;
mod history;
mod images;
mod left_out;
mod model;
mod notes;
mod planner;
mod progress;
mod push_condition;
mod records;
mod report;
mod runs;
mod text;
mod triggers;
mod trusted;
mod worktree;

pub use circleci::{CircleciCommands, HashedJob};
pub use history::Range;
pub use model::{CIRCLECI_EXPIRY_DAYS, GITHUB_EXPIRY_DAYS};
pub use report::Report;

use anyhow::{Result, bail};
use commit::State;
use configs::CommitConfig;
use model::PassStore;
use report::{CommitResult, Interrupted, JobTotals, Model, RangeInfo, Totals, rate};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use worktree::Worktree;

pub struct Options {
    /// The repository to replay
    pub repo: PathBuf,
    pub range: Range,
    /// A config to apply to every commit, in place of each commit's own
    pub config: Option<PathBuf>,
    /// How long a pass lasts
    pub expiry: Expiry,
    /// The workflows to replay; empty means every one that runs on each push
    pub workflows: Vec<String>,
    /// Average minutes per run, by job id
    pub durations: Option<BTreeMap<String, f64>>,
    /// Resolve floating toolchains (`stable`) as of each commit's date; `false` treats them as
    /// never changing (`--no-resolve`)
    pub resolve_channels: bool,
    /// Count image tags (`rust:latest`) as never changing (`--assume-fixed-images`). By default
    /// a job with one runs on every commit: no registry keeps a tag's past digests.
    pub assume_fixed_images: bool,
    /// Count command inputs' outputs as never changing (`--assume-fixed-commands`). By default
    /// a job with one runs on every commit: replay can't know what a command printed then.
    pub assume_fixed_commands: bool,
    /// A file to write each commit's result to, as a JSON line, as soon as it's replayed
    pub records: Option<PathBuf>,
    /// The setup job's commands, for a config that generates for CircleCI
    pub circleci: Option<std::sync::Arc<dyn CircleciCommands>>,
}

/// How long a pass lasts in the cache that keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiry {
    /// The provider's own: 7 idle days on GitHub, 15 days from the save on CircleCI
    Default,
    Days(u64),
    Never,
}

impl Expiry {
    fn days(self, default: u64) -> Option<u64> {
        match self {
            Expiry::Default => Some(default),
            Expiry::Days(days) => Some(days),
            Expiry::Never => None,
        }
    }
}

/// Set by Ctrl-C or SIGTERM; the replay stops before the next commit and reports what it
/// replayed.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

pub fn replay(options: &Options) -> Result<Report> {
    let commits = history::commits(&options.repo, &options.range)?;
    let Some(first) = commits.first() else {
        bail!("no commits to replay in that range");
    };
    let checked = options
        .config
        .as_ref()
        .map(|path| configs::check_fixed(path, &options.repo))
        .transpose()?;
    let branch = history::branch(&options.repo, &options.range);
    // Another handler (a second replay in one process) is already in place: keep it.
    let _ = ctrlc::set_handler(|| INTERRUPTED.store(true, Ordering::SeqCst));
    // The provider to model: the fixed config's, or the project's config as it is now.
    let current = match &checked {
        Some(config) => Some(config.providers.clone()),
        None => match configs::own(&options.repo)? {
            CommitConfig::Loaded(config) => Some(config.providers.clone()),
            _ => None,
        },
    };
    if let Some(providers) = &current
        && !providers.iter().any(|p| p == "github")
    {
        if !providers.iter().any(|p| p == "circleci") {
            bail!(
                "the config generates for {}, and `cigen replay` models GitHub Actions and \
                 CircleCI only",
                providers.join(", ")
            );
        }
        let Some(commands) = &options.circleci else {
            bail!("this build of cigen can't replay a CircleCI pipeline");
        };
        return replay_circleci(options, commands.as_ref(), &commits, branch);
    }

    let worktree = Worktree::new(&options.repo, &first.sha)?;
    let mut state = State {
        store: PassStore::new(options.expiry.days(GITHUB_EXPIRY_DAYS)),
        jobs: BTreeMap::new(),
        seen_workflows: BTreeSet::new(),
        left_out: BTreeMap::new(),
        always_runs: BTreeSet::new(),
        other_providers: false,
        left_out_jobs: BTreeMap::new(),
        unlisted_matrix: BTreeSet::new(),
        image_jobs: BTreeMap::new(),
        image_tags_run: options.resolve_channels && !options.assume_fixed_images,
        no_cigen: false,
        no_windows_release: None,
        planner_unread: None,
    };
    let mut results = Vec::with_capacity(commits.len());
    let mut trusted = BTreeMap::new();
    let floating = if options.assume_fixed_images {
        crate::hashing::floating::ReplayChannels::assuming_fixed_images()
    } else {
        crate::hashing::floating::ReplayChannels::default()
    };
    let floating = std::rc::Rc::new(if options.assume_fixed_commands {
        floating.assuming_fixed_commands()
    } else {
        floating
    });

    let mut progress = progress::Progress::new(commits.len(), options.records.as_deref())?;
    let mut interrupted = None;
    for (done, commit) in commits.iter().enumerate() {
        // The commit before this one is finished, however it ended.
        if let Some(last) = results.last() {
            progress.finished(done, last)?;
        }
        if INTERRUPTED.load(Ordering::SeqCst) {
            interrupted = Some(Interrupted {
                after: done,
                of: commits.len(),
            });
            break;
        }
        worktree.checkout(&commit.sha)?;
        // The checkout stays put until the next one, so git's listings are read once for loading
        // its config and hashing every job and matrix instance (#360), and never reused for
        // another commit.
        let _snapshot = crate::pathspec::Snapshot::begin();
        let own;
        // With `--config`, a commit its modules don't fit (no `Cargo.toml` yet) still runs CI:
        // the hash step fails there, so every job runs. The config as checked stands in.
        let mut module_error = None;
        let loaded = match (&options.config, &checked) {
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
            CommitConfig::Loaded(config) => {
                own = *config;
                &own
            }
            CommitConfig::Missing => {
                results.push(CommitResult {
                    no_config: true,
                    ..CommitResult::new(commit)
                });
                continue;
            }
            CommitConfig::Broken(error) => {
                results.push(CommitResult {
                    config_error: Some(error),
                    ..CommitResult::new(commit)
                });
                continue;
            }
        };
        if !config.providers.iter().any(|provider| provider == "github") {
            results.push(CommitResult {
                no_github: true,
                ..CommitResult::new(commit)
            });
            continue;
        }
        let hashable = module_error.is_none();
        let source = channels::source(options.resolve_channels, &floating, commit.time);
        let mut result = crate::hashing::floating::with_source(source, || {
            commit::replay_commit(
                config,
                worktree.path(),
                commit,
                &options.workflows,
                branch.as_deref(),
                hashable,
                &mut state,
            )
        });
        channels::check(&floating)?;
        trusted::note(config, &result, &mut trusted);
        result.module_error = module_error;
        results.push(result);
    }
    if interrupted.is_none()
        && let Some(last) = results.last()
    {
        progress.finished(results.len(), last)?;
    }
    drop(worktree);

    // A replay stopped early may not have reached the commits with that workflow yet.
    if interrupted.is_none()
        && let Some(missing) = options
            .workflows
            .iter()
            .find(|w| !state.seen_workflows.contains(*w))
    {
        let known: Vec<&str> = state.seen_workflows.iter().map(String::as_str).collect();
        bail!(
            "no commit in that range has a workflow named `{missing}` (workflows found: {})",
            if known.is_empty() {
                "none".to_string()
            } else {
                known.join(", ")
            }
        );
    }

    let mut totals = totals(&mut state.jobs, options.durations.as_ref());
    totals.trusted_jobs = trusted.len() as u64;
    totals.trusted_steps = trusted
        .values()
        .map(|steps: &BTreeSet<String>| steps.len() as u64)
        .sum();
    Ok(Report {
        estimate: true,
        model: Model {
            provider: "github",
            assume_pass: true,
            branch: "first-parent",
            replayed_branch: branch,
            expiry_days: options.expiry.days(GITHUB_EXPIRY_DAYS),
            workflows: (!options.workflows.is_empty()).then(|| options.workflows.clone()),
            config: options.config.as_ref().map_or_else(
                || "per-commit".to_string(),
                |path| path.display().to_string(),
            ),
            notes: notes::notes(
                &state,
                channels::note(options.resolve_channels, &floating),
                images::note(options, &state.image_jobs, first.time),
            ),
            resolve_channels: options.resolve_channels,
            assume_fixed_images: options.assume_fixed_images,
            assume_fixed_commands: options.assume_fixed_commands,
            floating_channels: floating.seen(),
        },
        // The commits replayed: all of them, unless it was stopped.
        range: RangeInfo {
            from: results.first().map(|c| c.sha.clone()),
            to: results.last().map(|c| c.sha.clone()),
            commits: results.len(),
        },
        interrupted,
        commits: results,
        jobs: state.jobs,
        left_out: state.left_out,
        left_out_jobs: state.left_out_jobs,
        trusted,
        totals,
    })
}

/// Replays a CircleCI pipeline (`circleci`), and reports it as a GitHub replay is reported.
fn replay_circleci(
    options: &Options,
    commands: &dyn CircleciCommands,
    commits: &[history::Commit],
    branch: Option<String>,
) -> Result<Report> {
    let pushed = circleci::check_branch(branch.as_deref())?;
    if !options.workflows.is_empty() {
        bail!("`--workflow` picks GitHub workflows; a CircleCI replay runs the whole pipeline");
    }
    let expiry_days = options.expiry.days(CIRCLECI_EXPIRY_DAYS);
    let mut store = PassStore::saved_once(expiry_days);
    let mut progress = progress::Progress::new(commits.len(), options.records.as_deref())?;
    let mut found = circleci::replay(
        options,
        commands,
        commits,
        pushed,
        &mut store,
        &mut progress,
    )?;
    let first = commits.first().map(|c| c.time).unwrap_or_default();
    let mut totals = totals(&mut found.jobs, options.durations.as_ref());
    totals.trusted_jobs = found.trusted.len() as u64;
    totals.trusted_steps = found.trusted.values().map(|s| s.len() as u64).sum();
    let floating = found.floating_seen.clone();
    let mut notes = notes::circleci(pushed, expiry_days, &found);
    notes.extend(images::note(options, &found.image_jobs, first));
    let interrupted = found.interrupted.then_some(Interrupted {
        after: found.results.len(),
        of: commits.len(),
    });
    Ok(Report {
        estimate: true,
        model: Model {
            provider: "circleci",
            assume_pass: true,
            branch: "first-parent",
            replayed_branch: branch.clone(),
            expiry_days,
            workflows: None,
            config: options.config.as_ref().map_or_else(
                || "per-commit".to_string(),
                |path| path.display().to_string(),
            ),
            notes,
            resolve_channels: options.resolve_channels,
            assume_fixed_images: options.assume_fixed_images,
            assume_fixed_commands: options.assume_fixed_commands,
            floating_channels: floating,
        },
        range: RangeInfo {
            from: found.results.first().map(|c| c.sha.clone()),
            to: found.results.last().map(|c| c.sha.clone()),
            commits: found.results.len(),
        },
        interrupted,
        commits: found.results,
        jobs: found.jobs,
        left_out: BTreeMap::new(),
        left_out_jobs: BTreeMap::new(),
        trusted: found.trusted,
        totals,
    })
}

fn totals(
    jobs: &mut BTreeMap<String, JobTotals>,
    durations: Option<&BTreeMap<String, f64>>,
) -> Totals {
    let mut totals = Totals::default();
    let (mut minutes_total, mut minutes_saved) = (0.0, 0.0);
    for (id, job) in jobs.iter_mut() {
        let runs = job.ran + job.skipped;
        job.skip_rate = rate(job.skipped, runs);
        job.always_runs = runs > 0 && job.always_ran == runs;
        totals.ran += job.ran;
        totals.skipped += job.skipped;
        if let Some(durations) = durations {
            match durations.get(id) {
                Some(&minutes) => {
                    job.minutes_per_run = Some(minutes);
                    minutes_total += minutes * runs as f64;
                    minutes_saved += minutes * job.skipped as f64;
                }
                None => totals.minutes_unknown.push(id.clone()),
            }
        }
    }
    totals.job_runs = totals.ran + totals.skipped;
    totals.skip_rate = rate(totals.skipped, totals.job_runs);
    if durations.is_some() {
        totals.minutes_total = Some(minutes_total);
        totals.minutes_saved = Some(minutes_saved);
    }
    totals
}
