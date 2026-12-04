//! `defaults.run.working-directory` moves where every `run:` step without its own
//! `working-directory` starts, cigen's generated steps included. Those find the config, the
//! cigen binary and the skip markers from the workspace root, so when a job or its workflow sets
//! a default, each gets `working-directory: ${{ github.workspace }}`. A user's steps keep the
//! default, as they were written for it.
use serde_yaml::{Mapping, Value};

/// Where cigen's generated `run:` steps start: the workspace root.
const WORKSPACE: &str = "${{ github.workspace }}";

/// Whether `map` (a workflow or a job) sets `defaults.run.working-directory`.
pub(crate) fn sets_default(map: &Mapping) -> bool {
    map.get("defaults")
        .and_then(|defaults| defaults.get("run"))
        .and_then(|run| run.get("working-directory"))
        .is_some()
}

/// Starts a generated `run:` step in the workspace root, unless it says where to start.
pub(crate) fn pin_to_workspace(step: &mut Mapping) {
    if step.contains_key("run") && !step.contains_key("working-directory") {
        step.insert(
            Value::String("working-directory".into()),
            Value::String(WORKSPACE.into()),
        );
    }
}
