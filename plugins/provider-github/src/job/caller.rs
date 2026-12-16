//! A job that calls a reusable workflow.
use crate::planner::Planning;
use crate::yaml::parse_yaml_value;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// A job that calls a reusable workflow (`github: { uses }`): GitHub refuses `runs-on` and
/// `steps` on it, so it's its `github:` keys and `needs` and nothing else. It has no inputs (the
/// config check refuses them), so it never skips and the planner never plans it; under the
/// planner it's guarded like any job it doesn't plan.
pub(super) fn reusable_caller(
    job: &JobDefinition,
    jobs: &[JobDefinition],
    planning: Option<&Planning>,
) -> anyhow::Result<Mapping> {
    let mut job_map = Mapping::new();
    for (key, value_yaml) in &job.extra {
        job_map.insert(Value::String(key.clone()), parse_yaml_value(value_yaml));
    }
    if !job.needs.is_empty() {
        job_map.insert(
            Value::String("needs".into()),
            Value::Sequence(job.needs.iter().cloned().map(Value::String).collect()),
        );
    }
    match planning {
        Some(planning) => planning.guard(job, &mut job_map)?,
        None => crate::left_out::guard(jobs, job, &mut job_map)?,
    }
    Ok(job_map)
}
