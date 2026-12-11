//! A local composite action's steps, read as the job's own steps are (#558 review, round 5).

use super::super::{Starts, Walk};
use crate::inputs::named::action::PLAIN;
use crate::inputs::named::inputs::{substituted, values};
use crate::inputs::paths::may_change_directory;
use anyhow::Result;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// How deep local actions are read inside each other, as `named/directory.rs` bounds them. That
/// walk's refusal doesn't stop this one, so without its own bound an action that calls itself
/// with ever-new inputs would be read until the stack overflows
/// (`tests/local_action_calls.rs`).
const CALLS: usize = 16;

impl Walk<'_> {
    /// The steps of the local composite action in `relative`, called with `with`. Each is read
    /// as a step of the job: its `${{ inputs.X }}` filled with the call's literal value or the
    /// input's default (`named::inputs`), and what the step reader can't read in its `run:`
    /// makes the job always run, naming the action. An input value cigen can't know is the
    /// other walk's to refuse (`named/directory.rs`).
    pub(super) fn composite_steps(
        &mut self,
        root: &Path,
        relative: &str,
        with: Option<&Value>,
    ) -> Result<()> {
        let Some(metadata) = metadata(root, relative)? else {
            return Ok(());
        };
        let Some(steps) = metadata.get("runs").and_then(|runs| runs.get("steps")) else {
            return Ok(());
        };
        let action = format!("the local action `./{relative}`");
        let Ok(steps) = substituted(steps, &values(&metadata, with)) else {
            return Ok(());
        };
        // An action that calls itself, through others or not, with the same inputs runs the
        // steps already being read. With other inputs it runs other steps, so it's read again,
        // as deep as the walk that hashes local actions goes (`named/directory.rs`).
        let call = (relative.to_string(), steps.to_string());
        if self.actions.contains(&call) {
            return Ok(());
        }
        if self.actions.len() >= CALLS {
            self.unplaced.insert(format!(
                "{action}, called through more than {CALLS} local actions"
            ));
            return Ok(());
        }
        // The action path, in a plain spelling, is the action's directory: a step starts in the
        // workspace, so `./<dir>` names it in a `run:` that can't move. In one that may, the
        // spelling is left to refuse, and any other use of it is the other walk's to refuse
        // (`named/action.rs`).
        let here = format!("./{relative}");
        let steps: Vec<Value> = (steps.as_array().into_iter().flatten())
            .map(|step| {
                let mut step = step.clone();
                if let Some(Value::String(run)) = step.get_mut("run")
                    && may_change_directory(run, !run.contains("lastpipe")).is_none()
                {
                    *run = PLAIN.replace_all(run, regex::NoExpand(&here)).into_owned();
                }
                step
            })
            .collect();
        // A composite action's step starts in the workspace, whatever the calling step's own
        // `working-directory`, and its `run:` names its `shell`.
        let starts = Starts {
            start: String::new(),
            dirs: BTreeSet::from([String::new()]),
            shell: None,
        };
        let before = self.unplaced.clone();
        self.actions.push(call);
        let read = (steps.iter())
            .filter_map(Value::as_object)
            .try_for_each(|step| self.object(step, &starts));
        self.actions.pop();
        read?;
        for why in self
            .unplaced
            .difference(&before)
            .cloned()
            .collect::<Vec<_>>()
        {
            self.unplaced.remove(&why);
            // A nested action's refusal names the innermost action only.
            let why = if why.contains(", in a step of the local action `") {
                why
            } else {
                format!("{why}, in a step of {action}")
            };
            self.unplaced.insert(why);
        }
        Ok(())
    }
}

/// The `action.yml` (or `action.yaml`) of the action in `relative`, if it reads as YAML.
fn metadata(root: &Path, relative: &str) -> Result<Option<Value>> {
    for name in ["action.yml", "action.yaml"] {
        if let Some(text) = crate::tree::read_to_string(root, &Path::new(relative).join(name))? {
            let Ok(yaml) = serde_yaml::from_str::<serde_yaml::Value>(&text) else {
                return Ok(None);
            };
            return Ok(Some(serde_json::to_value(yaml)?));
        }
    }
    Ok(None)
}
