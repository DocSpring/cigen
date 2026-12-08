//! Directories a step restores from a cache or an artifact into a temporary directory
//! (`actions/cache` with `path: /tmp/d`): their files come from wherever the cache was saved, and
//! cigen never sees them, so a later word under one makes the job always run
//! (`crate::inputs::paths::strict::restored`).

use super::Walk;
use serde_json::{Map, Value};

/// The actions that put a cache's or an artifact's files at `with.path`.
const RESTORES: &[&str] = &[
    "actions/cache",
    "actions/cache/restore",
    "actions/download-artifact",
];

impl Walk<'_> {
    /// Notes the temporary directories the step `map` restores into, for the steps after it.
    pub(super) fn restored(&self, map: &Map<String, Value>) {
        let Some(Value::String(uses)) = map.get("uses") else {
            return;
        };
        let action = uses.split('@').next().unwrap_or_default();
        if !RESTORES.contains(&action) {
            return;
        }
        let Some(Value::String(paths)) = map.get("with").and_then(|with| with.get("path")) else {
            return;
        };
        let mut carried = self.outside_written.borrow_mut();
        for line in paths.lines() {
            let Some(prefix) = super::super::paths::restored_prefix(line) else {
                continue;
            };
            if !carried.restored.contains(&prefix) {
                carried.restored.push(prefix);
            }
        }
    }
}
