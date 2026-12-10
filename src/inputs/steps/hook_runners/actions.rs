//! Actions that run a git hook runner (#558 review): `pre-commit/action`, `j178/prek-action`
//! and the `cloudposse/github-action-pre-commit` fork, in a step or in a local composite action's
//! steps, and a local action whose `run:` steps run one.

use super::super::Walk;
use crate::inputs::paths::{project_path, text_hook_runners};
use serde_json::{Map, Value};
use std::path::Path;

/// Actions that run a hook runner with options cigen doesn't read.
const RUNNER_ACTIONS: &[&str] = &[
    "pre-commit/action",
    "j178/prek-action",
    "cloudposse/github-action-pre-commit",
];

/// How many local actions deep cigen looks for one.
const MOST_NESTED: usize = 4;

/// The runner action `uses` names, lowercased, if it's one.
fn runner_action(uses: &str) -> Option<String> {
    let action = (uses.trim().split('@').next().unwrap_or_default()).to_lowercase();
    let action = action.trim_end_matches('/').to_string();
    RUNNER_ACTIONS.contains(&action.as_str()).then_some(action)
}

/// The `uses:` of each step of the composite action in `relative`.
fn action_uses(root: &Path, relative: &str) -> Vec<String> {
    let text = ["action.yml", "action.yaml"].iter().find_map(|name| {
        crate::tree::read_to_string(root, &Path::new(relative).join(name))
            .ok()
            .flatten()
    });
    let metadata: serde_yaml::Value = text
        .and_then(|text| serde_yaml::from_str(&text).ok())
        .unwrap_or_default();
    (metadata.get("runs").and_then(|runs| runs.get("steps")))
        .and_then(serde_yaml::Value::as_sequence)
        .into_iter()
        .flatten()
        .filter_map(|step| step.get("uses").and_then(serde_yaml::Value::as_str))
        .map(str::to_string)
        .collect()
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

    /// A local action (`relative`) whose `run:` steps run a hook runner, from a folder cigen
    /// doesn't see, or whose steps use a runner action, here or in a local action it uses.
    pub(in crate::inputs::steps) fn action_hook_runners(
        &mut self,
        root: &Path,
        relative: &str,
        runs: &[String],
    ) {
        if runs.iter().any(|run| !text_hook_runners(run).is_empty()) {
            self.unplaced.insert(format!(
                "a local action (`./{relative}`) that runs a git hook runner, whose config cigen \
                 doesn't read"
            ));
        }
        if let Some(action) = nested_runner_action(root, relative, 0) {
            self.unplaced.insert(format!(
                "a local action (`./{relative}`) that uses `{action}`, whose hook runs cigen \
                 doesn't read"
            ));
        }
    }
}

/// The runner action the composite action in `relative` uses, `depth` local actions deep or
/// below.
fn nested_runner_action(root: &Path, relative: &str, depth: usize) -> Option<String> {
    action_uses(root, relative).iter().find_map(|uses| {
        runner_action(uses).or_else(|| {
            let nested = uses.trim().strip_prefix("./").and_then(project_path)?;
            (depth < MOST_NESTED)
                .then(|| nested_runner_action(root, &nested, depth + 1))
                .flatten()
        })
    })
}
