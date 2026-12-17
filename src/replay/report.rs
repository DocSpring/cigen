//! What a replay found: per commit, per job and in total. `--format json` prints `Report` as it
//! is; the text form (`text`) says plainly that it's an estimate and what the model assumes.

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize)]
pub struct Report {
    /// Always true: a replay models CI, it doesn't measure it.
    pub estimate: bool,
    pub model: Model,
    pub range: RangeInfo,
    /// Ctrl-C or SIGTERM stopped the replay: the report covers the commits it finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interrupted: Option<Interrupted>,
    pub commits: Vec<CommitResult>,
    pub jobs: BTreeMap<String, JobTotals>,
    /// Workflows left out because GitHub's trigger filters keep them from running on every push
    /// to the replayed branch, with why. `--workflow` puts one back in.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub left_out: BTreeMap<String, String>,
    /// Jobs left out because they may not run on a push: a job whose `github:` block has an
    /// `if:`, and the jobs that need it, with why.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub left_out_jobs: BTreeMap<String, String>,
    /// The steps and keys each job trusts (`trust_inputs`) or sets aside (`strict_inputs:
    /// false`) at any commit it was counted at, by job id: its skips rest on the config's word
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub trusted: BTreeMap<String, BTreeSet<String>>,
    pub totals: Totals,
}

#[derive(Debug, Serialize)]
pub struct Model {
    /// The CI replayed: `github` (its workflows) or `circleci` (its setup job's plan)
    pub provider: &'static str,
    /// No CI history is read: every run is assumed to pass.
    pub assume_pass: bool,
    /// The history replayed: one branch's first-parent commits.
    pub branch: &'static str,
    /// The branch replayed, when git can name it, for the workflows' trigger filters
    pub replayed_branch: Option<String>,
    /// Days a pass marker survives: unused on GitHub, from its save on CircleCI; `null` with
    /// `--no-expiry`.
    pub expiry_days: Option<u64>,
    /// The workflows replayed; `null` means all of them
    pub workflows: Option<Vec<String>>,
    /// `per-commit` (each commit's own config) or the path of the config applied to every commit
    pub config: String,
    pub notes: Vec<String>,
    /// Floating toolchains resolve as of each commit's date; `false` with `--no-resolve`.
    pub resolve_channels: bool,
    /// Image tags (`rust:latest`) count as never changing (`--assume-fixed-images`). By default
    /// a job with one runs on every commit.
    pub assume_fixed_images: bool,
    /// Command inputs' outputs count as never changing (`--assume-fixed-commands`). By default
    /// a job with one runs on every commit.
    pub assume_fixed_commands: bool,
    /// The floating toolchains met, as `<toolchain> <channel>` (`rust stable`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub floating_channels: Vec<String>,
}

/// How far a stopped replay got: `after` commits of the `of` it was asked for.
#[derive(Debug, Serialize)]
pub struct Interrupted {
    pub after: usize,
    pub of: usize,
}

#[derive(Debug, Serialize)]
pub struct RangeInfo {
    pub from: Option<String>,
    pub to: Option<String>,
    pub commits: usize,
}

#[derive(Debug, Serialize)]
pub struct CommitResult {
    pub sha: String,
    pub date: String,
    pub subject: String,
    pub ran: Vec<String>,
    pub skipped: Vec<String>,
    /// The commit has no cigen config, so it's left out of the counts.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_config: bool,
    /// The commit's config doesn't load with this version of cigen (often one written for an
    /// older version), so it's left out of the counts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_error: Option<String>,
    /// The `--config` config's modules don't fit this commit (no `Cargo.toml` yet for the rust
    /// module), so CI's hash step would fail and every job runs: it's counted, every job as ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module_error: Option<String>,
    /// The commit's config doesn't generate for GitHub, the only provider replay models, so it's
    /// left out of the counts.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_github: bool,
    /// Jobs cigen couldn't hash at this commit. Each counts as ran: CI's hash step would fail,
    /// and a failed run records no pass.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hash_errors: Vec<HashError>,
    /// Each run's hash at this commit, by name (a matrix instance with its entry): the runs
    /// replay hashed, so not those that always run. It's what `cigen hash` computes, except that
    /// image tags, actions by tag or branch and floating toolchains go in as replay models them,
    /// not as a live `cigen hash` resolves them.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub hashes: std::collections::BTreeMap<String, String>,
}

impl CommitResult {
    pub fn new(commit: &super::history::Commit) -> Self {
        Self {
            sha: commit.sha.clone(),
            date: commit.date.clone(),
            subject: commit.subject.clone(),
            ran: Vec::new(),
            skipped: Vec::new(),
            no_config: false,
            config_error: None,
            module_error: None,
            no_github: false,
            hash_errors: Vec::new(),
            hashes: Default::default(),
        }
    }

    /// Whether the commit is in the counts.
    pub fn counted(&self) -> bool {
        !self.no_config && self.config_error.is_none() && !self.no_github
    }
}

#[derive(Debug, Serialize)]
pub struct HashError {
    pub job: String,
    pub error: String,
}

#[derive(Debug, Default, Serialize)]
pub struct JobTotals {
    pub ran: u64,
    pub skipped: u64,
    pub skip_rate: f64,
    /// The job never had a skip flow at any commit it ran (see `always_runs_because`), so CI
    /// never skips it.
    pub always_runs: bool,
    /// Why the job ran without a chance to skip, at any commit
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub always_runs_because: BTreeSet<String>,
    /// Runs without a skip flow
    #[serde(skip)]
    pub always_ran: u64,
    /// Under the planner, jobs that need this one and ran at a commit where it had passed, so it
    /// ran too: a skipped job gets no runner, and leaves nothing for a job that consumes from it
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub ran_for: BTreeSet<String>,
    /// Under the planner, jobs that have this one in their `after` and ran at a commit where it
    /// skipped: they consume nothing from it, so it didn't have to run with them
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub skipped_while: BTreeSet<String>,
    /// Under the planner, jobs that restore this one's `artifacts:` from its pass and ran at a
    /// commit where it skipped: they take nothing else from it, so it didn't have to run with them
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub restored_while: BTreeSet<String>,
    /// Runs per push, when that isn't one: the entries of a GitHub `strategy.matrix`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entries: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes_per_run: Option<f64>,
}

#[derive(Debug, Default, Serialize)]
pub struct Totals {
    /// Every job run the commits triggered: `ran` + `skipped`
    pub job_runs: u64,
    pub ran: u64,
    pub skipped: u64,
    pub skip_rate: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes_total: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes_saved: Option<f64>,
    /// Jobs with no entry in the durations file, left out of the minutes
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub minutes_unknown: Vec<String>,
    /// Steps and keys trusted (`trust_inputs`) or set aside (`strict_inputs: false`) in the jobs
    /// counted, and the jobs that hold them
    #[serde(skip_serializing_if = "is_zero")]
    pub trusted_steps: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub trusted_jobs: u64,
}

fn is_zero(count: &u64) -> bool {
    *count == 0
}

pub fn rate(skipped: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        skipped as f64 / total as f64
    }
}
