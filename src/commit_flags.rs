//! Which commit flags a pipeline's commit sets, and what that leaves out. The subject is
//! untrusted text from anyone who can push: it's read with `git` and only searched for each
//! flag's literal `subject`, never put into a shell or an expression.

use crate::schema::{CigenConfig, FlagEffect};
use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::path::Path;

/// What a commit's flags decide for its pipeline.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Decision {
    /// The flags the commit sets, by name.
    pub set: BTreeSet<String>,
    /// Flags the subject names that a fork's pull request may not set, by name.
    pub ignored: BTreeSet<String>,
    /// Whether every job runs (a set flag with `effect: rerun`).
    pub rerun: bool,
    /// The jobs, by the names they're generated as, that wait for a flag that isn't set.
    pub off: BTreeSet<String>,
    /// Every job that waits for a flag, by the name it's generated as.
    pub gated: BTreeSet<String>,
}

/// Decides for `subject` (the commit's first line) and `parameters`, the flags whose pipeline
/// parameter the pipeline was started with set to `true`. On a fork's pull request (`fork`), only
/// flags with `forks: true` count from the subject; a parameter is set by whoever started the
/// pipeline, so it counts on any. `config` must have its jobs expanded (one per instance, as
/// generated), so `off` holds the names the generated config uses.
pub fn decide(
    config: &CigenConfig,
    subject: &str,
    fork: bool,
    parameters: &BTreeSet<String>,
) -> Decision {
    let mut decision = Decision::default();
    for (name, flag) in &config.flags {
        let by_parameter = flag.parameter.is_some() && parameters.contains(name);
        let by_subject = !flag.subject.is_empty() && subject.contains(flag.subject.as_str());
        if !by_parameter && !by_subject {
            continue;
        }
        if !by_parameter && fork && !flag.forks {
            decision.ignored.insert(name.clone());
            continue;
        }
        decision.set.insert(name.clone());
        if flag.effect == Some(FlagEffect::Rerun) {
            decision.rerun = true;
        }
    }
    for (name, job) in config
        .jobs
        .iter()
        .filter(|(_, job)| !job.run_if_flag.is_empty())
    {
        decision.gated.insert(name.clone());
        if !job
            .run_if_flag
            .iter()
            .any(|flag| decision.set.contains(flag))
        {
            decision.off.insert(name.clone());
        }
    }
    decision
}

/// The subject of the commit checked out in `dir`: the first line of its message, read with
/// `git` (no shell). Git's own `%s` joins the lines of a first paragraph, so a flag on the
/// second line of a message without a blank line would count; the first line alone doesn't.
pub fn head_subject(dir: &Path) -> Result<String> {
    let output = crate::git::command(dir)
        .args(["log", "-1", "--format=%B", "HEAD"])
        .output()
        .context("running git to read the commit's subject")?;
    if !output.status.success() {
        bail!(
            "git couldn't read the commit's subject: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let message = String::from_utf8_lossy(&output.stdout);
    Ok(message
        .lines()
        .next()
        .unwrap_or_default()
        .trim_end_matches('\r')
        .to_string())
}

pub mod baseline;
pub mod contexts;
pub mod lists;
pub mod pipeline;

#[cfg(test)]
mod tests;
