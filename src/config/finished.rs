//! A job that waits for others whatever their result (#846): `after_all: finished`, or
//! `after: { jobs: [...], when: finished }`. It suits a job that reports on the run (posts the
//! failed jobs, pings a heartbeat), which must run after a failure too. On CircleCI each job it
//! waits for is required with the `terminal` status; on GitHub Actions its `if:` starts with
//! `!cancelled()`.
//!
//! Such a job always runs: it reports on this run, so a pass from an earlier one says nothing.
//! It has no `inputs` and no `skip` or `changed_from_main`, and no `after_all` job or gate waits
//! for it (`gates: false`). Nothing may need it or wait for it either: that job would run after
//! a failure too. It never turns a failure green: the jobs it waits for still fail the workflow
//! and the gate, whatever it does.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;
use serde_yaml::Value;

/// Reads a job's `after_all: finished` and `after: { jobs, when }` and writes them back as the
/// plain `after_all: true` and `after: [...]` the job's type reads. `Ok(true)` when the job
/// waits whatever the result; the problem with the key path under the job otherwise.
pub(super) fn take(job: &mut Value) -> Result<bool, (&'static str, String, String)> {
    let Some(job) = job.as_mapping_mut() else {
        return Ok(false);
    };
    let mut finished = false;
    if let Some(Value::String(value)) = job.get("after_all") {
        if value != "finished" {
            return Err((
                "after_all",
                format!("`after_all` takes `true`, `false` or `finished`, not `{value}`"),
                "Write `finished` to wait for every job whatever its result, or `true` for their passes.".into(),
            ));
        }
        job.insert("after_all".into(), Value::Bool(true));
        finished = true;
    }
    if let Some(Value::Mapping(after)) = job.get("after").cloned() {
        if let Some(key) = (after.keys())
            .filter_map(Value::as_str)
            .find(|key| !["jobs", "when"].contains(key))
        {
            return Err((
                "after",
                format!("`after` takes `jobs` and `when`, not `{key}`"),
                "Write `after: { jobs: [...], when: finished }`, or a plain list.".into(),
            ));
        }
        match after.get("when") {
            Some(Value::String(when)) if when == "finished" => {}
            Some(other) => {
                return Err((
                    "after",
                    format!("`after`'s `when` takes `finished`, not {}", describe(other)),
                    "Write `when: finished` to wait for the jobs whatever their result, or a plain list for their passes.".into(),
                ));
            }
            None => {
                return Err((
                    "after",
                    "`after` as a mapping needs `when: finished`".into(),
                    "Add `when: finished`, or write the jobs as a plain list.".into(),
                ));
            }
        }
        if job
            .get("after_all")
            .is_some_and(|all| all == &Value::Bool(true))
            && !finished
        {
            return Err((
                "after",
                "`after_all: true` waits for the other jobs' passes, but `after` says `when: finished`".into(),
                "Write `after_all: finished` to wait for every job whatever its result.".into(),
            ));
        }
        let jobs = after
            .get("jobs")
            .cloned()
            .unwrap_or(Value::Sequence(Vec::new()));
        job.insert("after".into(), jobs);
        finished = true;
    }
    Ok(finished)
}

fn describe(value: &Value) -> String {
    match value {
        Value::String(text) => format!("`{text}`"),
        other => format!("{other:?}"),
    }
}

/// What a job that waits whatever the result may not have, and who may not depend on it.
pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (name, job) in config.jobs.iter().filter(|(_, job)| job.after_finished) {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        let id = job.config_id.as_deref().unwrap_or(name);
        let error = |key: &str, message: String, fix: &str| {
            ConfigError::new(ErrorCode::InvalidFinishedWait, message)
                .at(&["workflows", workflow, "jobs", id, key])
                .suggest(fix)
        };
        let why = "it reports on this run, so it runs every time";
        if !job.inputs.is_empty() {
            errors.push(error(
                "inputs",
                format!("job `{name}` waits for jobs whatever their result, so it can't have `inputs`: {why}, and a pass from an earlier run would skip it"),
                "Remove `inputs`.",
            ));
        }
        if job.skip.is_some() {
            errors.push(error(
                "skip",
                format!("job `{name}` waits for jobs whatever their result, so it can't have `skip`: {why}"),
                "Remove `skip`.",
            ));
        }
        if job.changed_from_main {
            errors.push(error(
                "changed_from_main",
                format!("job `{name}` waits for jobs whatever their result, so it can't have `changed_from_main`: {why}"),
                "Remove `changed_from_main`, or limit the job with `triggers:`.",
            ));
        }
        if job.gates == Some(true) {
            errors.push(error(
                "gates",
                format!("job `{name}` waits for jobs whatever their result, so no `after_all` job may wait for it: it runs after a failure too"),
                "Remove `gates: true`: such a job never gates.",
            ));
        }
    }
    for (name, job) in &config.jobs {
        for (list, others) in [("needs", &job.needs), ("after", &job.after)] {
            let Some(other) = others.iter().find(|other| {
                config
                    .jobs
                    .get(*other)
                    .is_some_and(|other| other.after_finished)
            }) else {
                continue;
            };
            let workflow = job.workflow.as_deref().unwrap_or_default();
            let id = job.config_id.as_deref().unwrap_or(name);
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidFinishedWait,
                    format!("job `{name}` has `{other}` in its `{list}`, but `{other}` waits for jobs whatever their result, so `{name}` would run after a failure too"),
                )
                .at(&["workflows", workflow, "jobs", id, list])
                .suggest(format!("Take `{other}` out of `{name}`'s `{list}`, or have `{name}` wait for the same jobs itself.")),
            );
        }
    }
    errors
}
