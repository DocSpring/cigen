//! `skip: false` on a job (#949): the job has no `inputs` and runs on every commit on purpose, so
//! `cigen validate` doesn't warn about it beside jobs that skip
//! (`skip_flow::without_inputs`). Loading takes it out of the job before reading it, so the
//! job's `skip` stays a mode (`in_job`, `planner`), and sets `Job::skip_false`. Nothing generated
//! changes: a job without `inputs` already runs every time.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;
use serde_yaml::Value;

/// Takes `skip: false` out of the job's mapping (templates merged in), and says whether it was
/// there.
pub fn take(job: &mut Value) -> bool {
    let Value::Mapping(map) = job else {
        return false;
    };
    if map.get("skip") != Some(&Value::Bool(false)) {
        return false;
    }
    map.remove("skip");
    true
}

/// Refuses `skip: false` on a job with `inputs`: it can't stop a job with a hash skipping, and
/// `always_run: true` does that.
pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        if !job.skip_false || job.inputs.is_empty() {
            continue;
        }
        let workflow = job.workflow.as_deref().unwrap_or_default();
        let name = job.config_id.as_deref().unwrap_or(id);
        errors.push(
            ConfigError::new(
                ErrorCode::InvalidValue,
                format!("job `{name}` has `inputs`, so `skip: false` can't apply: it says a job without `inputs` runs every time on purpose"),
            )
            .at(&["workflows", workflow, "jobs", name, "skip"])
            .suggest("To run the job on every push and still give the jobs that need it a hash, use `always_run: true`; otherwise remove `inputs`."),
        );
    }
    errors
}
