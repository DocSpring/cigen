//! `cigen replay`: estimates how many job runs cigen would have skipped over a project's git
//! history, with no CI involved. Each commit is checked out in a temporary worktree and every
//! job is hashed exactly as `cigen hash --job` hashes it in CI (`crate::hashing`). Only what
//! generated CI could skip counts: GitHub workflows that run on every push to the branch
//! (`triggers`), and jobs with a skip flow (`crate::skip_flow`). The skip model is in `model`.

mod channels;
mod commit;
mod configs;
mod history;
mod images;
mod model;
mod planner;
mod push_condition;
mod report;
mod runs;
mod text;
mod triggers;
mod worktree;

pub use history::Range;
pub use model::GITHUB_EXPIRY_DAYS;
pub use report::Report;

use anyhow::{Result, bail};
use commit::State;
use configs::CommitConfig;
use model::PassStore;
use report::{CommitResult, JobTotals, Model, RangeInfo, Totals, rate};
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
    /// Days a pass survives unused; `None` never expires
    pub expiry_days: Option<u64>,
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
}

/// What every replay assumes, and which way each assumption moves the estimate.
const NOTES: &[&str] = &[
    "every commit counts as a push of its own; CI runs only on the last commit of each push, so \
     a branch pushed several commits at a time skips less than this says.",
    "every run is assumed to pass; a failed run records no pass, so real CI skips less.",
    "GitHub's cache has a size limit per repository (10 GB by default) and evicts the oldest \
     entries past it, so pass markers can go before 7 days and real CI skips less.",
    "pull requests aren't modelled; in CI they can also reuse the branch's passes, so real CI \
     skips more there.",
    "a GitHub `strategy.matrix` job counts one run per entry. In CI each entry has its own hash \
     and skips on its own, but every entry hashes the same inputs, so with every run passing they \
     skip or run together.",
];

/// Set by Ctrl-C or SIGTERM; the replay stops before the next commit.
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

    let worktree = Worktree::new(&options.repo, &first.sha)?;
    let mut state = State {
        store: PassStore::new(options.expiry_days),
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
    };
    let mut results = Vec::with_capacity(commits.len());
    let floating = std::rc::Rc::new(if options.assume_fixed_images {
        crate::hashing::floating::ReplayChannels::assuming_fixed_images()
    } else {
        crate::hashing::floating::ReplayChannels::default()
    });

    for (done, commit) in commits.iter().enumerate() {
        if INTERRUPTED.load(Ordering::SeqCst) {
            bail!(
                "interrupted after {done} of {} commits; the replay worktree is removed",
                commits.len()
            );
        }
        worktree.checkout(&commit.sha)?;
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
        result.module_error = module_error;
        results.push(result);
    }
    drop(worktree);

    if let Some(missing) = options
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

    let totals = totals(&mut state.jobs, options.durations.as_ref());
    Ok(Report {
        estimate: true,
        model: Model {
            assume_pass: true,
            branch: "first-parent",
            replayed_branch: branch,
            expiry_days: options.expiry_days,
            workflows: (!options.workflows.is_empty()).then(|| options.workflows.clone()),
            config: options.config.as_ref().map_or_else(
                || "per-commit".to_string(),
                |path| path.display().to_string(),
            ),
            notes: notes(
                &state,
                channels::note(options.resolve_channels, &floating),
                images::note(options, &state.image_jobs, first.time),
            ),
            resolve_channels: options.resolve_channels,
            assume_fixed_images: options.assume_fixed_images,
            floating_channels: floating.seen(),
        },
        range: RangeInfo {
            from: commits.first().map(|c| c.sha.clone()),
            to: commits.last().map(|c| c.sha.clone()),
            commits: commits.len(),
        },
        commits: results,
        jobs: state.jobs,
        left_out: state.left_out,
        left_out_jobs: state.left_out_jobs,
        totals,
    })
}

fn notes(state: &State, floating: Option<String>, images: Option<String>) -> Vec<String> {
    let mut notes: Vec<String> = NOTES.iter().map(|note| note.to_string()).collect();
    notes.extend(floating);
    notes.extend(images);
    if state.other_providers {
        notes.push(
            "only the GitHub workflows are modelled: CircleCI skips in a setup workflow replay \
             doesn't model yet."
                .to_string(),
        );
    }
    if !state.unlisted_matrix.is_empty() {
        let jobs: Vec<&str> = state.unlisted_matrix.iter().map(String::as_str).collect();
        notes.push(format!(
            "the `strategy.matrix` of {} comes from an expression, so each counts as one run per \
             commit however many entries it has.",
            jobs.join(", ")
        ));
    }
    if state.no_cigen {
        notes.push(
            "jobs and matrix entries on another OS or architecture than the `cigen_install` job \
             always run: they can't run the cigen the `cigen_install` job builds, and `cigen \
             generate` refuses their `inputs`."
                .to_string(),
        );
    }
    if let Some(version) = &state.no_windows_release {
        notes.push(format!(
            "Windows jobs and matrix entries always run: the release install step installs the \
             cigen that generated the workflow, and cigen {version} has no Windows release (the \
             first is {}). Set CIGEN_REPLAY_VERSION to model another release.",
            runs::FIRST_WINDOWS_RELEASE
        ));
    }
    notes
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
