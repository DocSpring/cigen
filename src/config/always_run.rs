//! `always_run: true` belongs on a job. On a step it would mean nothing cigen could keep: a job
//! that skips on its pass skips every step in it. On a job with no `inputs` it changes nothing:
//! such a job has no hash to skip on, so it already runs on every push.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, RunCommand, Step};
use serde_yaml::Value;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for (list, steps) in super::when_skipped::step_lists(job) {
            for (index, step) in steps.iter().enumerate() {
                if !sets_always_run(step) {
                    continue;
                }
                let index = index.to_string();
                let mut at = vec!["workflows", workflow, "jobs", id];
                at.extend(list);
                at.extend([index.as_str(), "always_run"]);
                errors.push(
                ConfigError::new(
                    ErrorCode::MisplacedAlwaysRun,
                    format!("`always_run` is a job key, not a step's: job `{id}` skips all its steps together"),
                )
                .at(&at)
                .suggest(format!(
                    "Move the step into a job of its own with `always_run: true`. A step that runs after `{id}`'s others goes in a job that needs `{id}`; one that must run first goes in a job `{id}` needs (or has in its `after`, if `{id}` uses nothing it makes)."
                )),
            );
            }
        }
        if job.always_run && job.inputs.is_empty() {
            errors.push(
                ConfigError::new(
                    ErrorCode::MisplacedAlwaysRun,
                    format!("job `{id}` has no `inputs`, so it already runs on every push"),
                )
                .at(&["workflows", workflow, "jobs", id, "always_run"])
                .suggest("Remove `always_run`, or give the job `inputs` so the jobs that need it can skip."),
            );
        }
    }
    errors
}

/// Whether a step has an `always_run` key of its own (passed through untouched otherwise).
fn sets_always_run(step: &Step) -> bool {
    let key = |map: &std::collections::BTreeMap<String, Value>| map.contains_key("always_run");
    match step {
        Step::Run(run) => {
            key(&run.extra)
                || matches!(&run.run, RunCommand::Options(options) if key(&options.extra))
        }
        Step::Uses(uses) => key(&uses.extra),
        Step::Custom(Value::Mapping(map)) => map.contains_key("always_run"),
        _ => false,
    }
}

/// `always_run` given a list at the job at `at` (its path): a list of branches is planned
/// (DIRECTION.md), so say so at the key, not serde's "expected a boolean" at the job.
pub(super) fn list_value(
    job: &serde_yaml::Value,
    document: &super::layout::Document,
    at: &[&str],
) -> Option<ConfigError> {
    let Some(serde_yaml::Value::Sequence(_)) =
        job.as_mapping().and_then(|job| job.get("always_run"))
    else {
        return None;
    };
    let mut key = at.to_vec();
    key.push("always_run");
    Some(
        document
            .error_at(
                ErrorCode::InvalidValue,
                &key,
                "`always_run` takes `true` or `false`; a list of branches isn't built yet",
            )
            .suggest("Use `true`, which runs the job on every push to any branch."),
    )
}
