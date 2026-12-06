//! A warning for a job without `inputs` that other jobs need: it runs on every commit, so every
//! job that needs it, directly or through other jobs, always runs too ([`super::skip_flow`]),
//! however their own `inputs` look. Users would only notice that nothing skips.

use super::{AlwaysRuns, SkipFlows, is_approval};
use crate::schema::CigenConfig;
use std::collections::{BTreeMap, BTreeSet};

/// The warning's code, stable for `--format json`.
pub const CODE: &str = "no_inputs_need";

/// Warns once for each job without `inputs` (a matrix job once, not per instance) that keeps
/// jobs with `inputs` from skipping, with how many. `config` is the config as the core expands
/// it (one job per matrix instance).
pub fn warn_no_inputs_needs(config: &CigenConfig, provider: &str) {
    for (job, dependents) in no_inputs_needs(config, provider) {
        let (count, verb) = if dependents == 1 {
            ("the job that needs it".to_string(), "runs")
        } else {
            (format!("the {dependents} jobs that need it"), "run")
        };
        let message = format!(
            "job `{job}` has no inputs, so it runs on every commit, and {count} (directly or through other jobs) always {verb} too; give it `inputs` to let them skip"
        );
        crate::report::warn(CODE, message.clone(), format!("warning: {message}"));
    }
}

/// Each job without `inputs` (by config id) that keeps jobs with `inputs` from skipping, with
/// how many of them (counting each matrix instance). Needs are read as generated, a stage's
/// included ([`SkipFlows`]).
pub fn no_inputs_needs(config: &CigenConfig, provider: &str) -> BTreeMap<String, usize> {
    let flows = SkipFlows::new(config);
    let config_id = |id: &str| {
        config
            .jobs
            .get(id)
            .and_then(|job| job.config_id.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let mut blocked: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (id, job) in &config.jobs {
        if job.inputs.is_empty() || flows.of(id, provider) != Err(AlwaysRuns::NeedAlwaysRuns) {
            continue;
        }
        for need in no_inputs_above(config, &flows, provider, id) {
            blocked
                .entry(config_id(&need))
                .or_default()
                .insert(id.clone());
        }
    }
    blocked
        .into_iter()
        .map(|(job, dependents)| (job, dependents.len()))
        .collect()
}

/// The jobs without `inputs` that `job_id` needs, directly or through other jobs, leaving out
/// the `cigen_install` job, approval jobs and reusable workflow callers.
fn no_inputs_above(
    config: &CigenConfig,
    flows: &SkipFlows,
    provider: &str,
    job_id: &str,
) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut found = BTreeSet::new();
    let mut queue = vec![job_id.to_string()];
    while let Some(id) = queue.pop() {
        for need in flows.needs_of(&id) {
            let Some(job) = config.jobs.get(need) else {
                continue;
            };
            let named = job.config_id.as_deref().unwrap_or(need);
            if config.cigen_install.job() == Some(named) || !seen.insert(need.clone()) {
                continue;
            }
            // An approval job hands nothing on (the rule looks through it), and a reusable
            // workflow caller can't have `inputs`, so neither is what to give them to.
            let caller = provider == "github" && crate::schema::is_reusable_caller(job);
            if job.inputs.is_empty() && !is_approval(job) && !caller {
                found.insert(need.clone());
            }
            queue.push(need.clone());
        }
    }
    found
}
