//! The text form of a replay report: it says plainly that it's an estimate, what the model
//! assumes, and what it left out.

use super::report::{CommitResult, Report};
use std::fmt::Write as _;

impl Report {
    pub fn to_text(&self, show_commits: bool) -> String {
        let mut out = String::new();
        let model = &self.model;
        let _ = writeln!(
            out,
            "cigen replay: an estimate from git history, not a measurement."
        );
        let expiry = match (model.expiry_days, model.provider) {
            (Some(days), "circleci") => {
                format!("a pass expires {days} days after it's saved (by commit date)")
            }
            (Some(days), _) => format!("a pass expires after {days} days unused (by commit date)"),
            (None, _) => "passes never expire".to_string(),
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
            || match model.provider {
                "circleci" => "the CircleCI pipeline, as its setup job continues it".to_string(),
                _ => "every one that runs on each push to the branch (use --workflow to choose)"
                    .to_string(),
            },
            |w| w.join(", "),
        );
        let _ = writeln!(out, "Workflows: {workflows}");
        if let Some(branch) = &model.replayed_branch {
            let _ = writeln!(out, "Branch: {branch}");
        }
        for (job, reason) in &self.left_out_jobs {
            let _ = writeln!(out, "  Left out job `{job}`: {reason}.");
        }
        for (workflow, reason) in &self.left_out {
            let _ = writeln!(
                out,
                "  Left out `{workflow}`: {reason}. GitHub's filter, not cigen, decides when it \
                 runs; name it with --workflow to count it anyway."
            );
        }
        match &self.interrupted {
            Some(stopped) => {
                let _ = writeln!(
                    out,
                    "Commits: {} of {} (interrupted: the counts cover the commits replayed)",
                    stopped.after, stopped.of
                );
            }
            None => {
                let _ = writeln!(out, "Commits: {}", self.range.commits);
            }
        }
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

        let unfit: Vec<&CommitResult> = self
            .commits
            .iter()
            .filter(|c| c.module_error.is_some())
            .collect();
        if let Some(first) = unfit.first() {
            let _ = writeln!(
                out,
                "  {} don't fit the config's modules, so CI's hash step would fail there: every job \
                 is counted as ran. The first, {}:",
                unfit.len(),
                short(&first.sha)
            );
            for line in first.module_error.iter().flat_map(|e| e.lines()) {
                let _ = writeln!(out, "    {line}");
            }
        }

        let no_github = self.commits.iter().filter(|c| c.no_github).count();
        if no_github > 0 {
            let _ = writeln!(
                out,
                "  {no_github} have a config with no GitHub provider and aren't counted (replay \
                 models only GitHub workflows)."
            );
        }
        for commit in self.commits.iter().filter(|c| !c.hash_errors.is_empty()) {
            for error in &commit.hash_errors {
                let _ = writeln!(
                    out,
                    "  {}: couldn't hash `{}`, counted as ran: {}",
                    short(&commit.sha),
                    error.job,
                    error.error.lines().next().unwrap_or_default()
                );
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
                } else if commit.no_github {
                    "no GitHub provider".to_string()
                } else {
                    let unfit = if commit.module_error.is_some() {
                        " (the config's modules don't fit: counted as ran)"
                    } else {
                        ""
                    };
                    format!(
                        "ran {}; skipped {}{unfit}",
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
            let reasons: Vec<&str> = job.always_runs_because.iter().map(String::as_str).collect();
            let mut parts: Vec<String> = Vec::new();
            if let Some(entries) = job.entries {
                parts.push(format!("{entries} matrix entries per push"));
            }
            match (job.always_runs, reasons.is_empty()) {
                (_, true) => {}
                (true, false) => parts.push(format!("always runs: {}", reasons.join("; "))),
                (false, false) => {
                    parts.push(format!("some runs can't skip: {}", reasons.join("; ")));
                }
            }
            if !job.ran_for.is_empty() {
                parts.push(format!(
                    "ran after passing when {} ran: they need it",
                    names(&job.ran_for)
                ));
            }
            if !job.skipped_while.is_empty() {
                parts.push(format!(
                    "skipped while {} ran: it's in their `after`, and they consume nothing from it",
                    names(&job.skipped_while)
                ));
            }
            if !job.restored_while.is_empty() {
                parts.push(format!(
                    "skipped while {} ran: they restore its `artifacts:` from its pass",
                    names(&job.restored_while)
                ));
            }
            let note = if parts.is_empty() {
                String::new()
            } else {
                format!("  ({})", parts.join("; "))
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
        if totals.trusted_steps > 0 {
            let _ = writeln!(
                out,
                "Trusted or set-aside steps: {} in {} job(s), whose skips rest on the config's word \
                 that each step's effects are covered by the job's inputs (`cigen explain` lists them).",
                totals.trusted_steps, totals.trusted_jobs
            );
        }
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

fn names(jobs: &std::collections::BTreeSet<String>) -> String {
    jobs.iter()
        .map(|job| format!("`{job}`"))
        .collect::<Vec<_>>()
        .join(", ")
}
