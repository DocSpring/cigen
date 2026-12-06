//! What `cigen_gate` accepts from the jobs it covers, under GitHub's planner (`skip: planner`).
//!
//! The gate is the workflow's one required check, so a job that should have run but didn't must
//! fail it: a green gate over a job that never ran is a false green. GitHub reports such a job as
//! `skipped`, the same as a job the plan skipped or whose own `if` was false, so cigen decides at
//! generate time why each job may skip on its own ([`skip_rules`]), and `cigen gate-check`
//! judges the run's results against that, and against what happened to each job's needs in the
//! run ([`judge`]).
//!
//! A job's skip is explained, and nothing else explains one:
//!
//! - **The plan skipped it.** A planned job whose plan is `skip` passed before with the same hash.
//! - **Its own `if` may be false.** A job with an `if` of its own that can be false skips for
//!   it: a main-only deploy on a pull request. An `if` of status functions only (`always()`,
//!   `!cancelled()`, `success()`, `true`, joined by `&&`) can't be false while the run goes on, so
//!   it explains nothing.
//! - **A job it needs skipped for its `if`.** In this run, a need ended `skipped`, and that skip
//!   was itself explained by an `if` (its own, or one further up): the job skips with it, through
//!   GitHub's implicit `success()` or the planner's need clauses. A need that ran, or that its
//!   plan skipped (the jobs after it still run), explains nothing.
//! - **A job it needs failed or was cancelled**, in this run, or skipped behind one that did. It
//!   skips, but the gate fails on that need's result anyway.
//!
//! The planner failing changes nothing: with no plan, no planned job's plan is `skip`, and every
//! job runs, so a job that skipped then is still unexplained.

use crate::planning::condition::configured_condition;
use crate::plugin::protocol::JobDefinition;
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

/// Why a job covered by the gate may end `skipped` on its own, apart from its needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipRule {
    /// Its own `if` may be false: any skip is explained.
    If,
    /// A planned job: a `skip` plan explains a skip.
    Plan,
    /// A job the planner leaves out: nothing of its own explains a skip.
    Never,
}

impl SkipRule {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::If => "if",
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
            "if" => Self::If,
            "plan" => Self::Plan,
            "never" => Self::Never,
            other => bail!("unknown skip rule `{other}`: expected `if`, `plan` or `never`"),
        })
    }
}

/// A job's rule and the jobs it needs among those the gate covers, as `gate-check` takes it:
/// `<rule>` or `<rule>:<need>,<need>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRule {
    pub rule: SkipRule,
    pub needs: Vec<String>,
}

impl fmt::Display for JobRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.rule)?;
        if !self.needs.is_empty() {
            write!(f, ":{}", self.needs.join(","))?;
        }
        Ok(())
    }
}

impl FromStr for JobRule {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        let (rule, needs) = value.split_once(':').unwrap_or((value, ""));
        let needs: Vec<String> = needs
            .split(',')
            .filter(|need| !need.is_empty())
            .map(str::to_string)
            .collect();
        Ok(Self {
            rule: rule
                .parse()
                .with_context(|| format!("in the job rule `{value}`"))?,
            needs,
        })
    }
}

/// The status functions GitHub evaluates while a run goes on: an `if` of only these, joined by
/// `&&`, is true unless the run is cancelled or a need failed, so it never explains a skip.
const ALWAYS_TRUE: [&str; 5] = [
    "always()",
    "!cancelled()",
    "success()",
    "true",
    "!failure()",
];

/// Whether a job's own `if` may be false: any `if` but none, or one of status functions only.
fn may_be_false(job: &JobDefinition) -> Result<bool> {
    Ok(configured_condition(job)?.is_some_and(|condition| {
        let mut condition: String = condition
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        if let Some(inner) = condition
            .strip_prefix("${{")
            .and_then(|rest| rest.strip_suffix("}}"))
        {
            condition = inner.to_string();
        }
        !condition
            .split("&&")
            .all(|term| ALWAYS_TRUE.contains(&term))
    }))
}

/// Each of `jobs`' rule, where `planned` holds the jobs the planner plans. A need outside `jobs`
/// (another workflow's) can't be one, so it's left out.
pub fn skip_rules(
    jobs: &[JobDefinition],
    planned: &BTreeSet<&str>,
) -> Result<BTreeMap<String, JobRule>> {
    let ids: BTreeSet<&str> = jobs.iter().map(|job| job.id.as_str()).collect();
    let mut rules = BTreeMap::new();
    for job in jobs {
        let rule = if may_be_false(job)? {
            SkipRule::If
        } else if planned.contains(job.id.as_str()) {
            SkipRule::Plan
        } else {
            SkipRule::Never
        };
        let needs = job
            .needs
            .iter()
            .filter(|need| ids.contains(need.as_str()))
            .cloned()
            .collect();
        rules.insert(job.id.clone(), JobRule { rule, needs });
    }
    Ok(rules)
}

/// One job's outcome in a run, as the gate sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobOutcome {
    pub name: String,
    pub rule: JobRule,
    /// GitHub's `needs.<job>.result`: `success`, `failure`, `cancelled` or `skipped`.
    pub result: String,
    /// The job's plan (`run`, `skip`), or empty when it has none: not planned, or no planner.
    pub plan: String,
}

/// Why a skipped job skipped, as far as the run shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// Its plan was `skip`: the jobs after it still run, so it explains none of theirs.
    Plan,
    /// An `if` that may be false: its own, or that of a need that skipped for one.
    Condition,
    /// A need failed or was cancelled, or skipped behind one that did.
    Failure,
    /// Nothing explains it.
    Unexplained,
}

fn result_is(job: &JobOutcome, result: &str) -> bool {
    job.result.eq_ignore_ascii_case(result)
}

/// Why `name` skipped, memoized in `whys`; `visiting` guards against a cycle in the needs.
fn why<'a>(
    name: &'a str,
    by_name: &BTreeMap<&'a str, &'a JobOutcome>,
    whys: &mut BTreeMap<&'a str, Why>,
    visiting: &mut BTreeSet<&'a str>,
) -> Why {
    if let Some(why) = whys.get(name) {
        return *why;
    }
    let Some(job) = by_name.get(name) else {
        return Why::Unexplained;
    };
    if !visiting.insert(name) {
        return Why::Unexplained;
    }
    let reason = if job.rule.rule == SkipRule::If {
        Why::Condition
    } else if job.rule.rule == SkipRule::Plan && job.plan.eq_ignore_ascii_case("skip") {
        Why::Plan
    } else {
        let mut reason = Why::Unexplained;
        for need in &job.rule.needs {
            let Some(outcome) = by_name.get(need.as_str()) else {
                continue;
            };
            let from_need = if result_is(outcome, "failure") || result_is(outcome, "cancelled") {
                Why::Failure
            } else if result_is(outcome, "skipped") {
                match why(need, by_name, whys, visiting) {
                    Why::Condition => Why::Condition,
                    Why::Failure => Why::Failure,
                    Why::Plan | Why::Unexplained => Why::Unexplained,
                }
            } else {
                Why::Unexplained
            };
            if from_need == Why::Failure {
                reason = Why::Failure;
                break;
            }
            if from_need == Why::Condition {
                reason = Why::Condition;
            }
        }
        reason
    };
    visiting.remove(name);
    whys.insert(name, reason);
    reason
}

/// Why the run fails the gate, one line per job, or nothing when it passes. A result the gate
/// doesn't know (an empty one included) fails it: the gate fails closed. A skip behind a failed
/// need is reported through the need; every other unexplained skip is reported too.
pub fn judge(jobs: &[JobOutcome]) -> Vec<String> {
    let by_name: BTreeMap<&str, &JobOutcome> =
        jobs.iter().map(|job| (job.name.as_str(), job)).collect();
    let mut whys = BTreeMap::new();
    let mut problems = Vec::new();
    for job in jobs {
        let name = &job.name;
        let result = job.result.to_ascii_lowercase();
        match result.as_str() {
            "success" => {}
            "failure" => problems.push(format!("`{name}` failed")),
            "cancelled" => problems.push(format!("`{name}` was cancelled")),
            "skipped" => {
                if why(name, &by_name, &mut whys, &mut BTreeSet::new()) == Why::Unexplained {
                    problems.push(unexplained(job));
                }
            }
            other => problems.push(format!(
                "`{name}` has a result the gate doesn't know (`{other}`), so it can't tell \
                 whether the job passed"
            )),
        }
    }
    problems
}

fn unexplained(job: &JobOutcome) -> String {
    let name = &job.name;
    let why = match job.rule.rule {
        SkipRule::Plan => format!(
            "the plan for it was {}",
            if job.plan.is_empty() {
                "missing (so every job runs)".to_string()
            } else {
                format!("`{}`", job.plan)
            }
        ),
        _ => "the planner leaves it out, so it runs on every commit".to_string(),
    };
    format!(
        "`{name}` was skipped, but it should have run: {why}, it has no `if` of its own that may \
         be false, and no job it needs skipped for one, failed or was cancelled"
    )
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
