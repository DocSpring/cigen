//! Actions that run a git hook runner (#558 review): `pre-commit/action`, `j178/prek-action`
//! and the `cloudposse/github-action-pre-commit` fork, in a step or in a local composite action's
//! steps, and a local action whose `run:` steps run one, however deeply nested.
//!
//! At a version cigen has read, with literal inputs, `pre-commit/action` and `j178/prek-action`
//! each run one command, read as a step that runs it (round 6). Any other version, the fork, or
//! an input that's an expression makes the job always run.

use super::super::{Starts, Walk};
use crate::inputs::paths::text_hook_runners;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// `pre-commit/action` v3.0.0 and v3.0.1 (`action.yml`, the same in both) run
/// `pre-commit run --show-diff-on-failure --color=always ${{ inputs.extra_args }}` in a
/// composite step at the workspace root, `extra_args` defaulting to `--all-files`. The tags and
/// the commits they name.
const PRE_COMMIT_REFS: &[&str] = &[
    "v3.0.0",
    "v3.0.1",
    "646c83fcd040023954eafda54b4db0192ce70507",
    "2c7b3805fd2a0fd8c1884dcaebf91fc102a13ecd",
];

/// `j178/prek-action` v3.1.0 and v3.1.1 (the same `action.yml`, `src/inputs.ts`, `src/main.ts`
/// and `src/prek.ts`) run `prek run --show-diff-on-failure --color=always <args>` in
/// `working-directory` (default `.`), `<args>` being `extra_args` if set, else `extra-args`
/// (default `--all-files`), split as words. `install-only: true` runs nothing. The tags and the
/// commits they name.
const PREK_REFS: &[&str] = &[
    "v3.1.0",
    "v3.1.1",
    "44924fe9ef4a6f88253c4b6b1bf11c689d3ce53d",
    "7b101f8338a08d2bd6fdb3625e4e7692428763a3",
];

/// What a runner action step runs.
enum Runs {
    Nothing,
    Command(String),
    Refused(String),
}

/// What the runner action `action` at `reference` runs, called with `with`.
fn runs(action: &str, reference: &str, with: Option<&Map<String, Value>>) -> Runs {
    let read = match action {
        "pre-commit/action" => PRE_COMMIT_REFS.contains(&reference),
        "j178/prek-action" => PREK_REFS.contains(&reference),
        _ => false,
    };
    if !read {
        return Runs::Refused(format!("`{action}`, whose hook runs cigen doesn't read"));
    }
    let empty = Map::new();
    let with = with.unwrap_or(&empty);
    let mut inputs = std::collections::BTreeMap::new();
    for (key, value) in with {
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        if text.contains("${{") {
            return Runs::Refused(format!(
                "`{action}` with its input `{key}` set by an expression"
            ));
        }
        // GitHub matches input names case-insensitively (`EXTRA_ARGS:` sets `extra_args`).
        inputs.insert(key.to_lowercase(), text);
    }
    let input = |key: &str| inputs.get(key).cloned();
    // Two spellings of one input: GitHub keeps one, and cigen can't tell which.
    if inputs.len() < with.len() {
        return Runs::Refused(format!("`{action}` with an input given twice"));
    }
    let options = "run --show-diff-on-failure --color=always";
    if action == "pre-commit/action" {
        let extra = input("extra_args").unwrap_or_else(|| "--all-files".into());
        return Runs::Command(format!("pre-commit {options} {extra}"));
    }
    match input("install-only").as_deref() {
        None | Some("false" | "False" | "FALSE") => {}
        Some("true" | "True" | "TRUE") => return Runs::Nothing,
        Some(other) => {
            return Runs::Refused(format!("`{action}` with `install-only: {other}`"));
        }
    }
    let directory = input("working-directory").unwrap_or_default();
    if !matches!(directory.trim_end_matches('/'), "" | ".") {
        return Runs::Refused(format!(
            "`{action}` with `working-directory: {directory}`, a folder other than the root"
        ));
    }
    let extra = (input("extra_args").filter(|args| !args.is_empty()))
        .or_else(|| input("extra-args"))
        .unwrap_or_else(|| "--all-files".into());
    Runs::Command(format!("prek {options} {extra}"))
}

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
    /// A step that uses a runner action: the command it runs, read from the workspace root as a
    /// step's `run:` is, or why the job always runs.
    pub(in crate::inputs::steps) fn pre_commit_action(&mut self, step: &Map<String, Value>) {
        let Some(Value::String(uses)) = step.get("uses") else {
            return;
        };
        let Some(action) = runner_action(uses) else {
            return;
        };
        let reference = uses.trim().split_once('@').map_or("", |(_, at)| at);
        match runs(
            &action,
            reference,
            step.get("with").and_then(Value::as_object),
        ) {
            Runs::Nothing => {}
            Runs::Refused(why) => {
                self.unplaced.insert(why);
            }
            Runs::Command(command) => {
                let starts = Starts {
                    start: String::new(),
                    dirs: BTreeSet::from([String::new()]),
                    shell: None,
                };
                self.text(&command, &starts, true);
            }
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
