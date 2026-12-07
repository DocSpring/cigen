//! The job definition as its hash reads it.

use crate::inputs;
use anyhow::Result;

/// The job as its hash reads it: everything but `always_run`, which decides only whether the
/// job skips, never what it does, so turning it on or off keeps the passes of the jobs that
/// need it.
pub(super) fn hashed_json(job: &crate::schema::Job) -> Result<String> {
    let mut value = serde_json::to_value(job)?;
    if let Some(map) = value.as_object_mut() {
        map.remove("always_run");
    }
    inputs::canonical_json(&value)
}
