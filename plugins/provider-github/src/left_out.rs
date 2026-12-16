//! Jobs behind a job its `triggers:` leave out of a run (#833). GitHub skips the left-out job
//! through its `if:`, and its implicit `success()` would skip every job after it too, directly
//! or not. A job that follows one gets a guard like the planner's (`planner/jobs.rs`): it runs
//! when each of its needs succeeded, or was left out by its triggers in this run. Left out is
//! read from the run's own facts (the need's trigger expression), never from its result, so a
//! need that should have run and didn't still holds the job back.
use cigen::planning::condition;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

/// `!(<expression>)` for a need its triggers may leave out of a run: the alternative to the
/// need's success in a guard. `None` for any other job.
pub(crate) fn alternative(jobs: &[JobDefinition], need: &str) -> Option<String> {
    let job = jobs.iter().find(|job| job.id == need)?;
    (!job.left_out_unless.is_empty()).then(|| format!("!({})", job.left_out_unless))
}

/// Whether a job its triggers may leave out is among the jobs `job` waits for, directly or not.
pub(crate) fn follows_one(jobs: &[JobDefinition], job: &JobDefinition) -> bool {
    let by_id: BTreeMap<&str, &JobDefinition> =
        jobs.iter().map(|job| (job.id.as_str(), job)).collect();
    let mut seen = BTreeSet::new();
    let mut queue: Vec<&str> = job.needs.iter().map(String::as_str).collect();
    while let Some(need) = queue.pop() {
        let Some(found) = by_id.get(need) else {
            continue;
        };
        if !found.left_out_unless.is_empty() {
            return true;
        }
        if seen.insert(need) {
            queue.extend(found.needs.iter().map(String::as_str));
        }
    }
    false
}

/// Without the planner: replaces the `if` of a job that follows a left-out job with
/// `!cancelled()`, a clause for each of its needs, then its own `if`. A job whose own `if`
/// decides for itself (`always()`, `failure()`, `cancelled()`) keeps it.
pub(crate) fn guard(
    jobs: &[JobDefinition],
    job: &JobDefinition,
    job_map: &mut Mapping,
) -> anyhow::Result<()> {
    if !follows_one(jobs, job) {
        return Ok(());
    }
    let own = condition::own_condition(&job.id, job_map.get("if"))?;
    if own.as_deref().is_some_and(condition::decides_itself) {
        return Ok(());
    }
    let needs: Vec<String> = match job_map.get("needs") {
        Some(Value::Sequence(needs)) => needs
            .iter()
            .filter_map(|need| need.as_str().map(str::to_string))
            .collect(),
        Some(Value::String(need)) => vec![need.clone()],
        _ => Vec::new(),
    };
    let mut clauses = vec!["!cancelled()".to_string()];
    for need in &needs {
        let passed = format!("needs.{need}.result == 'success'");
        clauses.push(match alternative(jobs, need) {
            Some(left_out) => format!("({passed} || {left_out})"),
            None => passed,
        });
    }
    if let Some(own) = own {
        clauses.push(format!("({own})"));
    }
    job_map.insert(
        "if".into(),
        Value::String(format!("${{{{ {} }}}}", clauses.join(" && "))),
    );
    Ok(())
}
