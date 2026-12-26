//! Which jobs of a GitHub workflow the planner (`skip: planner`) plans, and why it leaves out
//! the others. The GitHub provider generates the planner from this, and `cigen plan` run
//! locally reads the same answer, so the two never disagree.

pub mod checkout;
pub mod condition;
mod downloads;
pub mod forced_needs;
mod install;
pub mod local;
pub mod matrix;
mod os;
pub mod producers;
pub mod restored;
pub mod runners;
pub mod warnings;

pub use downloads::{downloads_across_after, downloads_artifacts, may_pass_on_nothing};
pub use install::{
    cigen_from, expression_runner_values, install_job, on_hosted_linux, on_hosted_macos,
    on_hosted_windows, runner_platforms, runner_reads_vars, runs_in_container, runs_on_value,
    stated_runner_reads_vars,
};
pub use matrix::runs_github_matrix;
pub use os::{ARCH_REASON, HOSTED_WINDOWS_CHECKOUT, WINDOWS_EOL_REASON, WINDOWS_REASON};

use crate::plugin::protocol::JobDefinition;
use anyhow::Result;
use std::collections::BTreeMap;

/// The job that runs in a planned job's place when the plan skips it (`when_skipped:`, #545):
/// this, then the job's id.
pub const STAND_IN_PREFIX: &str = "cigen_skipped_";

/// The keys of a job's rendered GitHub job that its stand-in takes too: where and how it runs,
/// with what, and GitHub's own matrix (`strategy`), so a stand-in that reads `matrix` runs once
/// for each of the job's instances. The job's `if` holds for the stand-in as well (#585).
pub const STAND_IN_JOB_KEYS: &[&str] = &[
    "strategy",
    "runs-on",
    "container",
    "env",
    "environment",
    "permissions",
    "defaults",
    "timeout-minutes",
    "continue-on-error",
];

/// Job `id`'s pass key, `cigen/<scheme>/<generation>/<job>/<hash>`, where the planner looks
/// its pass up and records it. The hash covers the job's runner, so the key needs no OS part. A
/// job that runs GitHub's own matrix records one pass for all its entries under its unit hash,
/// which has a domain of its own (`hashing::matrix::unit_hash`).
pub fn pass_key(id: &str, hash: &str) -> String {
    format!("cigen/1/0/{id}/{hash}")
}

/// The reason given for a job that calls a reusable workflow (`github: { uses }`).
pub const REUSABLE_CALLER: &str =
    "it calls a reusable workflow, whose own jobs check nothing cigen hashes";

/// The reason given for a job whose own `if` calls `failure()`, `always()` or `cancelled()`.
pub const SELF_DECIDED: &str =
    "its `if` calls `failure()`, `always()` or `cancelled()`, so it decides itself when it runs";

/// The reason [`unplanned_reason`] gives for a job with `inputs` that a job it needs makes always
/// run; [`reason_text`] names that job.
pub const NEED_ALWAYS_RUNS: &str = "a job it needs always runs";

/// The reason [`no_skip_flow_reason`] gives for a job a step cigen can't read leaves without a
/// skip flow (`JobDefinition.refused`); [`reason_text`] names the step and why (#614).
pub const REFUSED_STEP: &str = "it has a step cigen can't read all of";

/// Why a job without a skip flow (`JobDefinition.skip_flow`) always runs: it has no inputs, its
/// checkout keeps its hash from reading this commit's files, it sets `always_run`, or a job it needs always runs (`cigen::skip_flow`), as a marker [`reason_text`] spells out.
pub fn no_skip_flow_reason(job: &JobDefinition) -> &'static str {
    if job.source_files.is_empty() {
        "it has no inputs to check"
    } else if let Some(reason) = checkout::tree_reason(job) {
        reason
    } else if job.always_run {
        // Its own setting first, even when a job it needs always runs as well.
        "it sets `always_run`"
    } else if !job.refused.is_empty() {
        REFUSED_STEP
    } else {
        NEED_ALWAYS_RUNS
    }
}

/// `reason` (from [`unplanned_reason`] or [`no_skip_flow_reason`]) as said of `job` among the
/// workflow's `jobs`: [`NEED_ALWAYS_RUNS`] names the job without inputs that it needs, and the
/// need it reaches it through.
pub fn reason_text(
    reason: &str,
    job: &JobDefinition,
    jobs: &[JobDefinition],
    install_job: Option<&str>,
) -> String {
    if reason == REFUSED_STEP && !job.refused.is_empty() {
        return format!("{REFUSED_STEP}, {}", job.refused);
    }
    if reason == runners::NEEDS_SEPARATE_RUNNER {
        return runners::separate_need_text(job, jobs).unwrap_or_else(|| reason.to_string());
    }
    if reason != NEED_ALWAYS_RUNS {
        return reason.to_string();
    }
    let Some((floating, via)) = no_inputs_need(job, jobs, install_job) else {
        return reason.to_string();
    };
    let how = match via {
        Some(via) => format!("which it needs through `{via}`"),
        None => "which it needs".to_string(),
    };
    let need = jobs.iter().find(|candidate| candidate.id == floating);
    let why = match need {
        Some(need) if need.extra.contains_key("uses") => {
            "calls a reusable workflow, which cigen doesn't hash".to_string()
        }
        Some(need) if !need.refused.is_empty() && !need.source_files.is_empty() => {
            format!("has a step cigen can't read all of, {}", need.refused)
        }
        _ => "has no inputs".to_string(),
    };
    format!(
        "`{floating}`, {how}, {why}, so it runs on every commit, and what this job uses can change on any commit"
    )
}

/// The first job without inputs, or with a step cigen refuses (`refused`), that `job` needs,
/// breadth first, and the direct need it's
/// reached through (`None` when it's a direct need). The install job doesn't count.
fn no_inputs_need<'a>(
    job: &'a JobDefinition,
    jobs: &'a [JobDefinition],
    install_job: Option<&str>,
) -> Option<(&'a str, Option<&'a str>)> {
    let find = |id: &str| jobs.iter().find(|candidate| candidate.id == id);
    let mut seen = std::collections::BTreeSet::new();
    let mut queue: std::collections::VecDeque<(&str, Option<&str>)> =
        job.needs.iter().map(|need| (need.as_str(), None)).collect();
    while let Some((id, via)) = queue.pop_front() {
        if install_job == Some(id) || !seen.insert(id) {
            continue;
        }
        let Some(need) = find(id) else {
            continue;
        };
        if need.source_files.is_empty()
            || need.extra.contains_key("uses")
            || !need.refused.is_empty()
        {
            return Some((id, via));
        }
        let via = via.or(Some(id));
        queue.extend(need.needs.iter().map(|next| (next.as_str(), via)));
    }
    None
}

/// Why the planner leaves a job out, or `None` if it plans it.
pub fn unplanned_reason(
    job: &JobDefinition,
    install_job: Option<&str>,
) -> Result<Option<&'static str>> {
    let own = condition::configured_condition(job)?;
    Ok(if install_job == Some(job.id.as_str()) {
        Some("it builds the cigen the planner runs")
    } else if own.as_deref().is_some_and(condition::decides_itself)
        && !own
            .as_deref()
            .is_some_and(|own| planned_despite_status(own, job))
    {
        // Before the other reasons, a reusable workflow caller's included: such a job mustn't
        // run its needs for them, as a job the planner always runs would (a notify job with
        // `if: failure()` would run every job), and its `if` must stay as written.
        Some(SELF_DECIDED)
    } else if job.extra.contains_key("uses") {
        Some(REUSABLE_CALLER)
    } else if job.skip_mode != "planner" {
        Some("`skip: in_job`")
    } else if let Some(reason) = checkout::tree_reason(job) {
        // Before `skip_flow`, which the same checkout options turn off.
        Some(reason)
    } else if !job.skip_flow {
        Some(no_skip_flow_reason(job))
    } else if let Some(reason) = runs_github_matrix(job)
        .then(|| matrix::matrix_reason(job))
        .flatten()
    {
        Some(reason)
    } else if let Some(reason) = os::os_reason(job) {
        Some(reason)
    } else if let Some(reason) = os::arch_reason(job) {
        Some(reason)
    } else if let Some(reason) = checkout::own_reason(job) {
        Some(reason)
    } else {
        None
    })
}

/// Whether a job whose own `if` decides for itself (`own`) is planned all the same: it calls
/// `always()` or `!cancelled()`, so it runs when everything it needs passed (never a `failure()`
/// or a bare `cancelled()`, which can't pass on a green run, so would never record and would run
/// the jobs it needs on every push), and downloads artifacts. Left out, it would
/// run while the plan skipped a job it downloads from, which then uploads nothing (#240).
/// Planned, the plan runs those jobs whenever it runs, and it keeps its own `if`.
pub fn planned_despite_status(own: &str, job: &JobDefinition) -> bool {
    condition::runs_when_needs_pass(own) && downloads_artifacts(job)
}

/// What the planner does with a workflow's jobs.
pub struct WorkflowPlanning<'a> {
    /// Each job's reason for being left out, or `None` if the planner plans it.
    pub reasons: BTreeMap<&'a str, Option<&'static str>>,
    /// The `actions/checkout` options the planner checks out with: those every planned job sets
    /// that change the checked-out files ([`checkout`]).
    pub checkout: BTreeMap<String, String>,
}

/// [`unplanned_reason`] for every job of a workflow, then the checkout options planned jobs
/// must agree on: when they don't, those that set any are left out too.
pub fn workflow_planning<'a>(
    jobs: &'a [JobDefinition],
    install_job: Option<&str>,
) -> Result<WorkflowPlanning<'a>> {
    let mut reasons = BTreeMap::new();
    for job in jobs {
        let reason = unplanned_reason(job, install_job)?.or_else(|| {
            // The planner runs before a separate runner's job, so it can't hash the jobs that
            // need it as they hash themselves (#1019).
            (!runners::separate_needs(job, jobs).is_empty())
                .then_some(runners::NEEDS_SEPARATE_RUNNER)
        });
        reasons.insert(job.id.as_str(), reason);
    }
    let candidates: Vec<&JobDefinition> = jobs
        .iter()
        .filter(|job| reasons[job.id.as_str()].is_none())
        .collect();
    let (checkout, disagreeing) = checkout::shared(&candidates);
    for id in disagreeing {
        reasons.insert(id, Some(checkout::DISAGREES));
    }
    Ok(WorkflowPlanning { reasons, checkout })
}
