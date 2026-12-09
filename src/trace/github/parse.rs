//! The API's JSON as a trace's jobs and steps.

use super::super::{Job, Step};
use serde_json::Value;

pub(super) fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// An API timestamp (`2026-12-09T01:02:03Z`) in microseconds since the Unix epoch.
pub(super) fn time(value: Option<&Value>) -> Option<i64> {
    let text = value?.as_str()?;
    text.parse::<jiff::Timestamp>()
        .ok()
        .map(|time| time.as_microsecond())
}

/// A job from the API; `zero` (the run's start) stands in for a time the API leaves out.
pub(super) fn job(value: &Value, zero: i64) -> Job {
    let steps = value
        .get("steps")
        .and_then(Value::as_array)
        .map(|steps| {
            steps
                .iter()
                .map(|step| Step {
                    name: text_of(step, "name"),
                    started: time(step.get("started_at")),
                    completed: time(step.get("completed_at")),
                    conclusion: text_of(step, "conclusion"),
                })
                .collect()
        })
        .unwrap_or_default();
    let created = time(value.get("created_at"))
        .or_else(|| time(value.get("started_at")))
        .unwrap_or(zero);
    Job {
        name: text_of(value, "name"),
        created,
        started: time(value.get("started_at")),
        completed: time(value.get("completed_at")),
        conclusion: text_of(value, "conclusion"),
        runner: text_of(value, "runner_name"),
        url: text_of(value, "html_url"),
        steps,
    }
}
