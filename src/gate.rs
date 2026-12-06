//! What `cigen_gate` accepts from the jobs it covers, under GitHub's planner (`skip: planner`).
//!
//! The gate is the workflow's one required check, so a job that should have run but didn't must
//! fail it: a green gate over a job that never ran is a false green. GitHub reports such a job as
//! `skipped`, the same as a job the plan skipped or whose own `if` was false, so cigen decides at
//! generate time which skips each job may have ([`skip_rule`]), and `cigen gate-check` judges
//! the run's results against them ([`judge`]).
//!
//! The skips the gate allows, and nothing else:
//!
//! - **The plan skipped it.** A planned job whose plan is `skip` passed before with the same hash.
//! - **Its own `if` may be false.** A job with an `if` of its own (other than `success()` or
//!   `true`) may skip for it: a main-only deploy on a pull request.
//! - **A job it needs may skip for its own `if`.** It then skips with that job, through GitHub's
//!   implicit `success()` or the planner's need clauses: the jobs after a main-only deploy.
//! - **A job it needs failed or was cancelled.** It skips, but the gate fails on that need's
//!   result anyway, so the skip needs no rule of its own.
//!
//! A job the planner leaves out, with none of those, never skips: its condition runs it whenever
//! its needs passed or were planned to skip. A planned job without them skips only on a `skip`
//! plan. The planner failing changes nothing: with no plan, no planned job's plan is `skip`, and
//! every job runs, so a job that skipped then is still unexplained.

use crate::planning::condition::configured_condition;
use crate::plugin::protocol::JobDefinition;
use anyhow::{Result, bail};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

/// When a job covered by the gate may end `skipped`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipRule {
    /// Its own `if`, or that of a job it needs, may be false: any skip is explained.
    Any,
    /// A planned job: only a `skip` plan explains a skip.
    Plan,
    /// A job the planner leaves out: it never skips unless a need failed.
    Never,
}

impl SkipRule {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Plan => "plan",
            Self::Never => "never",
        }
    }
}

impl fmt::Display for SkipRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SkipRule {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        Ok(match value {
            "any" => Self::Any,
            "plan" => Self::Plan,
            "never" => Self::Never,
            other => bail!("unknown skip rule `{other}`: expected `any`, `plan` or `never`"),
        })
    }
}

/// Whether a job's own `if` may be false: any `if` but none, `success()` or `true`.
fn may_be_false(job: &JobDefinition) -> Result<bool> {
    Ok(configured_condition(job)?.is_some_and(|condition| {
        let condition = condition.trim().to_ascii_lowercase();
        condition != "success()" && condition != "true"
    }))
}

/// Each of `jobs`' skip rule, where `planned` holds the jobs the planner plans. A need outside
/// `jobs` (another workflow's) can't be one, so it's ignored.
pub fn skip_rules(
    jobs: &[JobDefinition],
    planned: &BTreeSet<&str>,
) -> Result<BTreeMap<String, SkipRule>> {
    let by_id: BTreeMap<&str, &JobDefinition> =
        jobs.iter().map(|job| (job.id.as_str(), job)).collect();
    let mut conditional = BTreeSet::new();
    for job in jobs {
        if may_be_false(job)? {
            conditional.insert(job.id.as_str());
        }
    }
    let mut rules = BTreeMap::new();
    for job in jobs {
        rules.insert(
            job.id.clone(),
            skip_rule(job, &by_id, &conditional, planned.contains(job.id.as_str())),
        );
    }
    Ok(rules)
}

fn skip_rule(
    job: &JobDefinition,
    by_id: &BTreeMap<&str, &JobDefinition>,
    conditional: &BTreeSet<&str>,
    planned: bool,
) -> SkipRule {
    // Its own `if`, or that of any job it needs, directly or through others.
    let mut seen = BTreeSet::new();
    let mut queue = vec![job.id.as_str()];
    while let Some(id) = queue.pop() {
        if conditional.contains(id) {
            return SkipRule::Any;
        }
        if seen.insert(id)
            && let Some(job) = by_id.get(id)
        {
            queue.extend(job.needs.iter().map(String::as_str));
        }
    }
    if planned {
        SkipRule::Plan
    } else {
        SkipRule::Never
    }
}

/// One job's outcome in a run, as the gate sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobOutcome {
    pub name: String,
    pub rule: SkipRule,
    /// GitHub's `needs.<job>.result`: `success`, `failure`, `cancelled` or `skipped`.
    pub result: String,
    /// The job's plan (`run`, `skip`), or empty when it has none: not planned, or no planner.
    pub plan: String,
}

/// Why the run fails the gate, one line per job, or nothing when it passes. A result the gate
/// doesn't know (an empty one included) fails it: the gate fails closed.
pub fn judge(jobs: &[JobOutcome]) -> Vec<String> {
    let mut problems = Vec::new();
    for job in jobs {
        let name = &job.name;
        match job.result.as_str() {
            "success" => {}
            "failure" => problems.push(format!("`{name}` failed")),
            "cancelled" => problems.push(format!("`{name}` was cancelled")),
            "skipped" => match job.rule {
                SkipRule::Any => {}
                SkipRule::Plan if job.plan == "skip" => {}
                SkipRule::Plan => problems.push(format!(
                    "`{name}` was skipped, but it should have run: the plan for it was {}, and \
                     neither it nor any job it needs has an `if` of its own",
                    if job.plan.is_empty() {
                        "missing (so every job runs)".to_string()
                    } else {
                        format!("`{}`", job.plan)
                    }
                )),
                SkipRule::Never => problems.push(format!(
                    "`{name}` was skipped, but it should have run: the planner leaves it out, so \
                     it runs on every commit, and neither it nor any job it needs has an `if` of \
                     its own"
                )),
            },
            other => problems.push(format!(
                "`{name}` has a result the gate doesn't know (`{other}`), so it can't tell \
                 whether the job passed"
            )),
        }
    }
    // A skip that a failed need explains is reported through the need: only the skips remain to
    // be explained when nothing failed.
    let failed = jobs
        .iter()
        .any(|job| matches!(job.result.as_str(), "failure" | "cancelled"));
    if failed {
        problems.retain(|problem| !problem.contains("was skipped"));
    }
    problems
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
