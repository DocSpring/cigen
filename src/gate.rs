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
//! - **Its own `if` may be false.** A job with an `if` of its own that can be false while every
//!   need succeeded skips for it: a main-only deploy on a pull request. An `if` of status
//!   functions only that's true then (`always()`, `!cancelled()`, `success()`, `true`,
//!   `success() || failure()`) explains nothing (`gate_condition.rs`). Where the gate gets the
//!   `if` evaluated again in its run (`gate_own.rs`), only one that was false there explains the
//!   skip; one that was true leaves the job to the rules below, as if it had none.
//! - **A job it needs skipped for its `if`.** In this run, a need ended `skipped`, and that skip
//!   was itself explained by an `if` (its own, or one further up): the job skips with it. A job
//!   the planner guards (a planned job, or one after a planned job, whose `if` doesn't decide for
//!   itself) reads only its direct needs, through the planner's need clauses, which take a
//!   need's `skip` plan as a pass. Any other job keeps GitHub's own `success()` (`*`), which
//!   reads every job further up: any skip up its chain, a plan's included, explains its own.
//!   And no skipped job explains one whose own `if` is still true when one skipped (`always()`,
//!   `!cancelled()`, `!failure()`, written `!`): it runs whatever the jobs before it did.
//! - **A job further up failed or was cancelled**, in this run, or a need skipped behind one that
//!   did. It skips, but the gate fails on that job's result anyway.
//!
//! The planner failing never fails the gate: with no plan, no planned job's plan is `skip`, and
//! every job runs, so most skips then are still unexplained. But GitHub's `failure()` and
//! `success()` read the planner too, as every planned job needs it: a `*` or `!` job with a
//! planned job up its chain skips when it fails, and its result explains that skip.

use crate::planning::condition::{configured_condition, decides_itself};
use crate::plugin::protocol::JobDefinition;
use anyhow::{Context, Result, bail};
use condition::Own;
pub use own::OwnValues;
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
    /// A planned job's stand-in (`when_skipped:`, #545), which runs exactly when the job's plan
    /// is `skip`: any other plan, or none, explains a skip; a `skip` plan doesn't.
    StandIn,
}

impl SkipRule {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::If => "if",
            Self::Plan => "plan",
            Self::Never => "never",
            Self::StandIn => "stand_in",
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
            "stand_in" => Self::StandIn,
            other => {
                bail!("unknown skip rule `{other}`: expected `if`, `plan`, `never` or `stand_in`")
            }
        })
    }
}

/// Which skips of the jobs a job needs explain its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeedSkips {
    /// A need that skipped for an `if`, or failed: the planner guards the job with clauses for
    /// each of its needs, which take a need's `skip` plan as a pass.
    Conditional,
    /// Any job further up that skipped, its plan's skips too, or failed: the planner leaves the
    /// job's `if` as GitHub reads it (one that calls `failure()`, `always()` or `cancelled()`,
    /// or a job with no planned job before it), and GitHub's `success()` reads every job it
    /// depends on, directly or not. Written `*` after the rule.
    Any,
    /// Only a job further up that failed or was cancelled: the job's own `if` runs it past
    /// skipped jobs (`always()`, `!failure()`). Written `!` after the rule.
    Failed,
}

impl NeedSkips {
    const fn marker(self) -> &'static str {
        match self {
            Self::Conditional => "",
            Self::Any => "*",
            Self::Failed => "!",
        }
    }
}

/// A job's rule, which of its needs' skips explain its own, and the jobs it needs among those the
/// gate covers, as `gate-check` takes it: `<rule>[*|!][:<need>,<need>]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRule {
    pub rule: SkipRule,
    pub need_skips: NeedSkips,
    pub needs: Vec<String>,
}

impl fmt::Display for JobRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.rule, self.need_skips.marker())?;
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
        let (rule, need_skips) = if let Some(rule) = rule.strip_suffix('*') {
            (rule, NeedSkips::Any)
        } else if let Some(rule) = rule.strip_suffix('!') {
            (rule, NeedSkips::Failed)
        } else {
            (rule, NeedSkips::Conditional)
        };
        let needs: Vec<String> = needs
            .split(',')
            .filter(|need| !need.is_empty())
            .map(str::to_string)
            .collect();
        Ok(Self {
            rule: rule
                .parse()
                .with_context(|| format!("in the job rule `{value}`"))?,
            need_skips,
            needs,
        })
    }
}

/// Each of `jobs`' rule, where `planned` holds the jobs the planner plans. A need outside `jobs`
/// (another workflow's) can't be one, so it's left out.
pub fn skip_rules(
    jobs: &[JobDefinition],
    planned: &BTreeSet<&str>,
) -> Result<BTreeMap<String, JobRule>> {
    let ids: BTreeSet<&str> = jobs.iter().map(|job| job.id.as_str()).collect();
    let by_id: BTreeMap<&str, &JobDefinition> =
        jobs.iter().map(|job| (job.id.as_str(), job)).collect();
    let mut rules = BTreeMap::new();
    for job in jobs {
        let condition = configured_condition(job)?;
        let own = match &condition {
            Some(condition) => condition::own(condition)
                .with_context(|| format!("job '{}' (`skip: planner`)", job.id))?,
            None => Own::SkipsWithNeeds,
        };
        let rule = if own == Own::MayBeFalse {
            SkipRule::If
        } else if planned.contains(job.id.as_str()) {
            SkipRule::Plan
        } else {
            SkipRule::Never
        };
        // The planner guards a planned job, and one after a planned job, with clauses that read
        // only the jobs it needs, unless its own `if` decides for itself (`Planning::guard`).
        // Any other job keeps GitHub's own `success()`, which reads every job further up.
        let guarded = !condition.as_deref().is_some_and(decides_itself)
            && (planned.contains(job.id.as_str()) || follows_a_planned_job(job, &by_id, planned));
        // A job whose own `if` may be false reads its needs this way when the `if` is true in
        // the run (`gate_own.rs`) and false after a skipped need.
        let need_skips = match own {
            Own::RunsPastSkippedNeeds => NeedSkips::Failed,
            Own::SkipsWithNeeds | Own::MayBeFalse if !guarded => NeedSkips::Any,
            _ => NeedSkips::Conditional,
        };
        let needs = job
            .needs
            .iter()
            .filter(|need| ids.contains(need.as_str()))
            .cloned()
            .collect();
        rules.insert(
            job.id.clone(),
            JobRule {
                rule,
                need_skips,
                needs,
            },
        );
    }
    Ok(rules)
}

/// Whether any job `job` depends on, directly or not, is planned.
fn follows_a_planned_job(
    job: &JobDefinition,
    by_id: &BTreeMap<&str, &JobDefinition>,
    planned: &BTreeSet<&str>,
) -> bool {
    let mut seen = BTreeSet::new();
    let mut queue: Vec<&str> = job.needs.iter().map(String::as_str).collect();
    while let Some(need) = queue.pop() {
        if planned.contains(need) {
            return true;
        }
        if seen.insert(need)
            && let Some(need) = by_id.get(need)
        {
            queue.extend(need.needs.iter().map(String::as_str));
        }
    }
    false
}

/// The jobs whose results explain a skip of `job`: its needs, or, when its `if` is GitHub's own
/// status functions (`*` and `!`), every job it depends on, directly or not, as GitHub reads
/// them. `need_skips` says which skips of its needs explain its own in this run
/// ([`JobOutcome::effective`]).
fn before_with<'a>(
    job: &'a JobOutcome,
    need_skips: NeedSkips,
    by_name: &BTreeMap<&'a str, &'a JobOutcome>,
) -> Vec<&'a str> {
    if need_skips == NeedSkips::Conditional {
        return job.rule.needs.iter().map(String::as_str).collect();
    }
    let mut seen = BTreeSet::new();
    let mut queue: Vec<&str> = job.rule.needs.iter().map(String::as_str).collect();
    while let Some(need) = queue.pop() {
        if seen.insert(need)
            && let Some(outcome) = by_name.get(need)
        {
            queue.extend(outcome.rule.needs.iter().map(String::as_str));
        }
    }
    seen.into_iter().collect()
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
    /// Whether the planner plans the job: it needs `cigen_plan`.
    pub planned: bool,
    /// Its own `if`, as the gate's run evaluated it again (`gate_own.rs`), or None when it has
    /// none or the gate couldn't.
    pub own: Option<OwnValues>,
}

impl JobOutcome {
    /// Its rule and which skips of its needs explain its own, in this run: a job whose own `if`
    /// may be false, and was true in the case this run's needs gave it, is judged as a planned
    /// job, or one the planner leaves out, and runs past skipped needs when its `if` is true
    /// after one. The case is read from the jobs `before_with` names for the job's rule: one
    /// failed or was cancelled, else one skipped, else all passed.
    fn effective<'a>(
        &'a self,
        by_name: &BTreeMap<&'a str, &'a JobOutcome>,
    ) -> (SkipRule, NeedSkips) {
        let was_true = |own: OwnValues| {
            let needs = before_with(self, self.rule.need_skips, by_name);
            let any = |results: &[&str]| {
                needs.iter().any(|need| {
                    by_name
                        .get(need)
                        .is_some_and(|need| results.iter().any(|result| result_is(need, result)))
                })
            };
            // After a failed need the skip is explained through that need whatever this says;
            // the case is read for its own sake, as GitHub would.
            if any(&["failure", "cancelled"]) {
                own.need_failed
            } else if any(&["skipped"]) {
                own.need_skipped
            } else {
                own.needs_passed
            }
        };
        match (self.rule.rule, self.own) {
            (SkipRule::If, Some(own)) if was_true(own) => (
                if self.planned {
                    SkipRule::Plan
                } else {
                    SkipRule::Never
                },
                if own.need_skipped {
                    NeedSkips::Failed
                } else {
                    self.rule.need_skips
                },
            ),
            _ => (self.rule.rule, self.rule.need_skips),
        }
    }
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
    planner: &str,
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
    let (rule, need_skips) = job.effective(by_name);
    let reason = if rule == SkipRule::If {
        Why::Condition
    } else if rule == SkipRule::Plan && job.plan.eq_ignore_ascii_case("skip") {
        Why::Plan
    } else if rule == SkipRule::StandIn && !job.plan.eq_ignore_ascii_case("skip") {
        // Its job ran (or there was no plan), so it had nothing to stand in for. No job needs it.
        Why::Plan
    } else if reads_the_failed_planner(job, need_skips, by_name, planner) {
        Why::Failure
    } else {
        let mut reason = Why::Unexplained;
        for need in before_with(job, need_skips, by_name) {
            let Some(outcome) = by_name.get(need) else {
                continue;
            };
            let from_need = if result_is(outcome, "failure") || result_is(outcome, "cancelled") {
                Why::Failure
            } else if result_is(outcome, "skipped") {
                match (why(need, planner, by_name, whys, visiting), need_skips) {
                    (Why::Failure, _) => Why::Failure,
                    (_, NeedSkips::Failed) => Why::Unexplained,
                    (Why::Condition, _) | (Why::Plan, NeedSkips::Any) => Why::Condition,
                    (Why::Plan | Why::Unexplained, _) => Why::Unexplained,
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

/// Whether `job`'s `if` is GitHub's own status functions (`*` and `!`) and reads the planner,
/// which failed (`planner` is its result): GitHub's `failure()` and `success()` read every job
/// further up, and a planned job needs the planner. The planner's failure never fails the gate
/// itself, but it explains the skip.
fn reads_the_failed_planner(
    job: &JobOutcome,
    need_skips: NeedSkips,
    by_name: &BTreeMap<&str, &JobOutcome>,
    planner: &str,
) -> bool {
    // An own `if` that's true after a failed need runs the job anyway (`always()`).
    if job.own.is_some_and(|own| own.need_failed) {
        return false;
    }
    let failed = match need_skips {
        NeedSkips::Conditional => return false,
        // `failure()` is false after a cancelled job.
        NeedSkips::Failed => planner.eq_ignore_ascii_case("failure"),
        NeedSkips::Any => ["failure", "cancelled"]
            .iter()
            .any(|result| planner.eq_ignore_ascii_case(result)),
    };
    failed
        && (job.planned
            || before_with(job, need_skips, by_name)
                .iter()
                .any(|need| by_name.get(need).is_some_and(|need| need.planned)))
}

/// Why the run fails the gate, one line per job, or nothing when it passes, where `planner` is
/// the planner's own result. A result the gate doesn't know (an empty one included) fails it:
/// the gate fails closed. A skip behind a failed need is reported through the need; every other
/// unexplained skip is reported too.
pub fn judge(jobs: &[JobOutcome], planner: &str) -> Vec<String> {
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
                if why(name, planner, &by_name, &mut whys, &mut BTreeSet::new()) == Why::Unexplained
                {
                    problems.push(unexplained(job, &by_name));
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

fn unexplained<'a>(job: &'a JobOutcome, by_name: &BTreeMap<&'a str, &'a JobOutcome>) -> String {
    let name = &job.name;
    if job.rule.rule == SkipRule::StandIn {
        return format!(
            "`{name}` was skipped, but it should have run: it stands in for a job the plan \
             skipped, and reports in that job's place"
        );
    }
    let (rule, need_skips) = job.effective(by_name);
    let why = match rule {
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
    let needs = match need_skips {
        NeedSkips::Conditional => "no job it needs skipped for one, failed or was cancelled",
        NeedSkips::Any => "no job it depends on, directly or not, skipped, failed or was cancelled",
        NeedSkips::Failed => {
            "its own `if` runs it whatever the jobs before it did, and none of them failed or was \
             cancelled"
        }
    };
    let own = match job.rule.rule {
        SkipRule::If => "its own `if` was true in this run",
        _ => "it has no `if` of its own that may be false",
    };
    format!("`{name}` was skipped, but it should have run: {why}, {own}, and {needs}")
}

#[path = "gate_condition.rs"]
mod condition;

#[path = "gate_own.rs"]
pub mod own;

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
