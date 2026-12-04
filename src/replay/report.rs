//! What a replay found: per commit, per job and in total. `--format json` prints `Report` as it
//! is; the text form says plainly that it's an estimate and what the model assumes.

use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt::Write as _;

#[derive(Debug, Serialize)]
pub struct Report {
    /// Always true: a replay models CI, it doesn't measure it.
    pub estimate: bool,
    pub model: Model,
    pub range: RangeInfo,
    pub commits: Vec<CommitResult>,
    pub jobs: BTreeMap<String, JobTotals>,
    pub totals: Totals,
}

#[derive(Debug, Serialize)]
pub struct Model {
    /// No CI history is read: every run is assumed to pass.
    pub assume_pass: bool,
    /// The history replayed: one branch's first-parent commits.
    pub branch: &'static str,
    /// Days a pass marker survives unused; `null` with `--no-expiry`.
    pub expiry_days: Option<u64>,
    /// The workflows replayed; `null` means all of them
    pub workflows: Option<Vec<String>>,
    /// `per-commit` (each commit's own config) or the path of the config applied to every commit
    pub config: String,
    pub notes: Vec<&'static str>,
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
}

#[derive(Debug, Default, Serialize)]
pub struct JobTotals {
    pub ran: u64,
    pub skipped: u64,
    pub skip_rate: f64,
    /// The job has no `inputs`, so CI never skips it.
    pub always_runs: bool,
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
}

pub fn rate(skipped: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        skipped as f64 / total as f64
    }
}

impl Report {
    pub fn to_text(&self, show_commits: bool) -> String {
        let mut out = String::new();
        let model = &self.model;
        let _ = writeln!(
            out,
            "cigen replay: an estimate from git history, not a measurement."
        );
        let expiry = match model.expiry_days {
            Some(days) => format!("a pass expires after {days} days unused (by commit date)"),
            None => "passes never expire".to_string(),
        };
        let _ = writeln!(
            out,
            "Model: every run passed; a job skips when its hash already ran on an earlier commit \
             of this replay; first-parent history of one branch; {expiry}."
        );
        for note in &model.notes {
            let _ = writeln!(out, "Note: {note}");
        }
        let config = if model.config == "per-commit" {
            "each commit's own".to_string()
        } else {
            format!("{} for every commit", model.config)
        };
        let _ = writeln!(out, "Config: {config}");
        let workflows = model.workflows.as_ref().map_or_else(
            || "all (use --workflow to choose)".to_string(),
            |w| w.join(", "),
        );
        let _ = writeln!(out, "Workflows: {workflows}");
        let _ = writeln!(out, "Commits: {}", self.range.commits);
        let missing = self.commits.iter().filter(|c| c.no_config).count();
        if missing > 0 {
            let _ = writeln!(out, "  {missing} have no cigen config and aren't counted.");
        }
        let broken: Vec<&CommitResult> = self
            .commits
            .iter()
            .filter(|c| c.config_error.is_some())
            .collect();
        if let Some(first) = broken.first() {
            let _ = writeln!(
                out,
                "  {} have a config this cigen can't load and aren't counted. The first, {}:",
                broken.len(),
                short(&first.sha)
            );
            for line in first.config_error.iter().flat_map(|e| e.lines()) {
                let _ = writeln!(out, "    {line}");
            }
        }

        if show_commits {
            let _ = writeln!(out);
            for commit in &self.commits {
                let day = &commit.date[..commit.date.len().min(10)];
                let summary = if commit.no_config {
                    "no config".to_string()
                } else if commit.config_error.is_some() {
                    "config doesn't load".to_string()
                } else {
                    format!(
                        "ran {}; skipped {}",
                        list(&commit.ran),
                        list(&commit.skipped)
                    )
                };
                let _ = writeln!(
                    out,
                    "{} {day} {}: {summary}",
                    short(&commit.sha),
                    commit.subject
                );
            }
        }

        let _ = writeln!(out);
        let width = self.jobs.keys().map(String::len).max().unwrap_or(3).max(5);
        let _ = writeln!(
            out,
            "{:width$}  {:>6}  {:>7}  {:>9}",
            "job", "ran", "skipped", "skip rate"
        );
        for (id, job) in &self.jobs {
            let note = if job.always_runs {
                "  (no inputs: always runs)"
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "{id:width$}  {:>6}  {:>7}  {:>9}{note}",
                job.ran,
                job.skipped,
                percent(job.skip_rate)
            );
        }
        let totals = &self.totals;
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "Skipped {} of {} job runs ({}).",
            totals.skipped,
            totals.job_runs,
            percent(totals.skip_rate)
        );
        if let (Some(saved), Some(total)) = (totals.minutes_saved, totals.minutes_total) {
            let _ = write!(out, "Estimated CI minutes saved: {saved:.0} of {total:.0}");
            if totals.minutes_unknown.is_empty() {
                let _ = writeln!(out, ".");
            } else {
                let _ = writeln!(
                    out,
                    " (no duration given for {}).",
                    totals.minutes_unknown.join(", ")
                );
            }
        }
        out
    }
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(10)]
}

fn list(jobs: &[String]) -> String {
    if jobs.is_empty() {
        "nothing".to_string()
    } else {
        jobs.join(", ")
    }
}

fn percent(rate: f64) -> String {
    let value = rate * 100.0;
    if (value - value.round()).abs() < 0.05 {
        format!("{value:.0}%")
    } else {
        format!("{value:.1}%")
    }
}
