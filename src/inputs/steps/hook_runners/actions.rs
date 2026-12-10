//! Actions that run a git hook runner (#558 review): `pre-commit/action`, `j178/prek-action`
//! and the `cloudposse/github-action-pre-commit` fork, in a step or in a local composite action's
//! steps, and a local action whose `run:` steps run one, however deeply nested.

use super::super::Walk;
use crate::inputs::paths::text_hook_runners;
use serde_json::{Map, Value};

/// Actions that run a hook runner with options cigen doesn't read.
const RUNNER_ACTIONS: &[&str] = &[
    "pre-commit/action",
    "j178/prek-action",
    "cloudposse/github-action-pre-commit",
];

/// The runner action `uses` names, lowercased, if it's one.
fn runner_action(uses: &str) -> Option<String> {
    let action = (uses.trim().split('@').next().unwrap_or_default()).to_lowercase();
    let action = action.trim_end_matches('/').to_string();
    RUNNER_ACTIONS.contains(&action.as_str()).then_some(action)
}

impl Walk<'_> {
    /// A step that uses a runner action.
    pub(in crate::inputs::steps) fn pre_commit_action(&mut self, step: &Map<String, Value>) {
        let Some(Value::String(uses)) = step.get("uses") else {
            return;
        };
        if let Some(action) = runner_action(uses) {
            self.unplaced
                .insert(format!("`{action}`, whose hook runs cigen doesn't read"));
        }
    }
}

/// Why the steps of a local composite action (`runs.steps`) run a hook runner cigen can't
/// follow: a `run:` that runs one, from a folder and with options cigen doesn't see, or a
/// runner action. The walk that hashes local actions (`named/directory.rs`) asks it of every
/// one it reaches, nested ones included.
pub(in crate::inputs) fn action_steps_runner(steps: &Value) -> Option<String> {
    for step in steps.as_array()? {
        if let Some(action) = (step.get("uses").and_then(Value::as_str)).and_then(runner_action) {
            return Some(format!("uses `{action}` in a step"));
        }
        let run = step.get("run").and_then(Value::as_str).unwrap_or_default();
        if let Some((runner, _)) = text_hook_runners(run).first() {
            return Some(format!("runs `{runner}` in a step"));
        }
    }
    None
}
