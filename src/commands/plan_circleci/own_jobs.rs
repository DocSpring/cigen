//! cigen's own jobs in a continued config, as the plan finds them: the gates and the recorders.

use cigen::skip_flow::{CIRCLECI_RECORDER_PREFIX, CIRCLECI_RECORDS_VAR};
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The job that stands for the whole workflow in required checks.
const GATE: &str = "cigen_gate";
/// The gate's variable listing the jobs it checks, space-separated.
pub const GATE_JOBS: &str = "CIGEN_GATE_JOBS";

/// The recorders in `root`: a job named `cigen_record_<job>` with `CIGEN_RECORDS: <job>` in its
/// `environment`, keyed by name, with the job it records.
pub(super) fn recorders(root: &Value) -> BTreeMap<String, String> {
    let Some(jobs) = root.get("jobs").and_then(Value::as_mapping) else {
        return BTreeMap::new();
    };
    jobs.iter()
        .filter_map(|(name, job)| {
            let name = name.as_str()?;
            let records = job
                .get("environment")?
                .get(CIRCLECI_RECORDS_VAR)?
                .as_str()?;
            (name.strip_prefix(CIRCLECI_RECORDER_PREFIX) == Some(records))
                .then(|| (name.to_string(), records.to_string()))
        })
        .collect()
}

/// The gates in `root`: a job named `cigen_gate`, or `cigen_gate_<workflow>` for one of its
/// workflows, that has `CIGEN_GATE_JOBS` in its `environment`. Anything else is the user's job,
/// whose `requires` keep the jobs it needs (cigen reserves `cigen_` ids, but the plan doesn't
/// rely on that).
pub(super) fn gates(root: &Value) -> BTreeSet<String> {
    let workflows: Vec<&str> = root
        .get("workflows")
        .and_then(Value::as_mapping)
        .map(|workflows| workflows.keys().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let Some(jobs) = root.get("jobs").and_then(Value::as_mapping) else {
        return BTreeSet::new();
    };
    jobs.iter()
        .filter_map(|(name, job)| {
            let name = name.as_str()?;
            let named = name == GATE
                || name
                    .strip_prefix("cigen_gate_")
                    .is_some_and(|workflow| workflows.contains(&workflow));
            let checks = job
                .get("environment")
                .and_then(|env| env.get(GATE_JOBS))
                .is_some_and(Value::is_string);
            (named && checks).then(|| name.to_string())
        })
        .collect()
}
