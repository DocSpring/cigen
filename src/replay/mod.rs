//! `cigen replay`: estimates how many job runs cigen would have skipped over a project's git
//! history, with no CI involved. Each commit is checked out in a temporary worktree and every
//! job is hashed exactly as `cigen hash --job` hashes it in CI (`crate::hashing`); the skip
//! model is in `model`.

mod history;
mod model;
mod report;

pub use history::Range;
pub use model::GITHUB_EXPIRY_DAYS;
pub use report::Report;

use crate::config::{self, ConfigErrors};
use crate::hashing::{FileHasher, hash_job};
use crate::schema::CigenConfig;
use anyhow::{Result, bail};
use history::{Commit, Worktree};
use model::{Outcome, PassStore};
use report::{CommitResult, JobTotals, Model, RangeInfo, Totals, rate};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub struct Options {
    /// The repository to replay
    pub repo: PathBuf,
    pub range: Range,
    /// A config to apply to every commit, in place of each commit's own
    pub config: Option<PathBuf>,
    /// Days a pass survives unused; `None` never expires
    pub expiry_days: Option<u64>,
    /// The workflows to replay; empty means all of them
    pub workflows: Vec<String>,
    /// Average minutes per run, by job id
    pub durations: Option<BTreeMap<String, f64>>,
}

const NOTES: &[&str] = &[
    "workflow triggers (`on:`) aren't modelled: every replayed workflow runs on every commit.",
    "a matrix job counts once per commit, as one job id.",
    "pull requests aren't modelled: in CI they can also reuse the branch's passes.",
];

pub fn replay(options: &Options) -> Result<Report> {
    let commits = history::commits(&options.repo, &options.range)?;
    let Some(first) = commits.first() else {
        bail!("no commits to replay in that range");
    };
    let fixed = match &options.config {
        Some(path) => Some(load(path)?),
        None => None,
    };

    let worktree = Worktree::new(&options.repo, &first.sha)?;
    let mut store = PassStore::new(options.expiry_days);
    let mut jobs: BTreeMap<String, JobTotals> = BTreeMap::new();
    let mut results = Vec::with_capacity(commits.len());
    let mut seen_workflows = BTreeSet::new();

    for commit in &commits {
        worktree.checkout(&commit.sha)?;
        let own;
        let config = match &fixed {
            Some(config) => config,
            None => match own_config(worktree.path())? {
                CommitConfig::Loaded(config) => {
                    own = *config;
                    &own
                }
                CommitConfig::Missing => {
                    results.push(CommitResult {
                        no_config: true,
                        ..result(commit, Vec::new(), Vec::new())
                    });
                    continue;
                }
                CommitConfig::Broken(error) => {
                    results.push(CommitResult {
                        config_error: Some(error),
                        ..result(commit, Vec::new(), Vec::new())
                    });
                    continue;
                }
            },
        };

        // File digests are cached by path, so each commit starts a fresh cache.
        let mut files = FileHasher::new(None);
        let (mut ran, mut skipped) = (Vec::new(), Vec::new());
        for (id, job) in &config.jobs {
            let workflow = job.workflow.as_deref().unwrap_or("ci");
            seen_workflows.insert(workflow.to_string());
            if !options.workflows.is_empty() && !options.workflows.iter().any(|w| w == workflow) {
                continue;
            }
            let totals = jobs.entry(id.clone()).or_default();
            totals.always_runs = job.inputs.is_empty();
            let outcome = if totals.always_runs {
                Outcome::Ran
            } else {
                let hash = hash_job(config, id, worktree.path(), &mut files, None, None)?.hash;
                store.run(id, &hash, commit.time)
            };
            match outcome {
                Outcome::Ran => {
                    totals.ran += 1;
                    ran.push(id.clone());
                }
                Outcome::Skipped => {
                    totals.skipped += 1;
                    skipped.push(id.clone());
                }
            }
        }
        results.push(result(commit, ran, skipped));
    }
    drop(worktree);

    if let Some(missing) = options
        .workflows
        .iter()
        .find(|w| !seen_workflows.contains(*w))
    {
        let known: Vec<&str> = seen_workflows.iter().map(String::as_str).collect();
        bail!(
            "no commit in that range has a workflow named `{missing}` (workflows found: {})",
            if known.is_empty() {
                "none".to_string()
            } else {
                known.join(", ")
            }
        );
    }

    let totals = totals(&mut jobs, options.durations.as_ref());
    Ok(Report {
        estimate: true,
        model: Model {
            assume_pass: true,
            branch: "first-parent",
            expiry_days: options.expiry_days,
            workflows: (!options.workflows.is_empty()).then(|| options.workflows.clone()),
            config: options.config.as_ref().map_or_else(
                || "per-commit".to_string(),
                |path| path.display().to_string(),
            ),
            notes: NOTES.to_vec(),
        },
        range: RangeInfo {
            from: commits.first().map(|c| c.sha.clone()),
            to: commits.last().map(|c| c.sha.clone()),
            commits: commits.len(),
        },
        commits: results,
        jobs,
        totals,
    })
}

fn load(path: &Path) -> Result<CigenConfig> {
    config::load(path).map_err(|errors| config_error(path, errors))
}

enum CommitConfig {
    Loaded(Box<CigenConfig>),
    Missing,
    /// A config this version of cigen can't load, such as one written for an older version
    Broken(String),
}

/// The commit's own config. Errors name files relative to the repository, not the worktree.
fn own_config(root: &Path) -> Result<CommitConfig> {
    let relative = |text: String| text.replace(&format!("{}/", root.display()), "");
    let path = match config::find(root) {
        Ok(path) => path,
        // Both layouts at once is a broken config, not a missing one.
        Err(error) if root.join("cigen.yml").is_file() && root.join(".cigen").is_dir() => {
            return Ok(CommitConfig::Broken(relative(error.to_string())));
        }
        Err(_) => return Ok(CommitConfig::Missing),
    };
    Ok(match config::load(&path) {
        Ok(config) => CommitConfig::Loaded(Box::new(config)),
        Err(errors) => CommitConfig::Broken(relative(errors.to_string())),
    })
}

fn config_error(origin: &Path, errors: ConfigErrors) -> anyhow::Error {
    anyhow::anyhow!("the config at {} doesn't load:\n{errors}", origin.display())
}

fn result(commit: &Commit, ran: Vec<String>, skipped: Vec<String>) -> CommitResult {
    CommitResult {
        sha: commit.sha.clone(),
        date: commit.date.clone(),
        subject: commit.subject.clone(),
        ran,
        skipped,
        no_config: false,
        config_error: None,
    }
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
