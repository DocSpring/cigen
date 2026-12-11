//! Reading a step's value: its strings, lists and mappings, with the keys that decide where its
//! script runs.

use super::shells::quoted;
use super::{BASH_WITHOUT_ERREXIT, Starts, Walk};
use crate::inputs::paths::{Place, unquote};
use anyhow::Result;
use serde_json::Value;

impl Walk<'_> {
    /// Every file a string in `value` names, from where its step may be.
    pub(super) fn value(&mut self, value: &Value, starts: &Starts) -> Result<()> {
        match value {
            Value::String(text) => {
                if self.depth == 0 {
                    self.note_opaque_step(value);
                }
                self.text(text, starts, false);
            }
            Value::Array(items) => {
                for item in items {
                    self.value(item, starts)?;
                }
            }
            Value::Object(map) => {
                if self.depth == 0 {
                    self.step = map.contains_key("run").then(|| self.label(map));
                    // A `uses:` or `- modules:` step after an unread vouched step.
                    self.unvouchable_after(map, None);
                    self.note_opaque_step(value);
                }
                // Only a step's own mapping vouches for it (`enter_vouched`), never one inside.
                let outer = self.enter_vouched(map);
                self.depth += 1;
                let read = self.object(map, starts);
                self.depth -= 1;
                if let Some(outer) = outer {
                    self.vouch = outer;
                }
                read?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Every file the step (or the mapping in one) `map` names, from where it may be.
    fn object(&mut self, map: &serde_json::Map<String, Value>, starts: &Starts) -> Result<()> {
        self.local_action(map)?;
        self.action_installs_hooks(map);
        self.docker_action(map);
        self.restored(map);
        // A step's own working directory is relative to the workspace (on CircleCI, to
        // the job's working directory), so it starts from the root.
        let mut starts = starts.clone();
        let compose_before = self.compose_step_env(map);
        if let Some(Value::Object(env)) = map.get("env") {
            self.env_vars(
                env.iter()
                    .map(|(key, value)| (key.as_str(), value.as_str())),
            );
        }
        if let Some(Value::String(shell)) = map.get("shell") {
            starts.shell = self.shell(shell);
        }
        for key in ["working-directory", "working_directory"] {
            let Some(Value::String(own)) = map.get(key) else {
                continue;
            };
            match self.written_directory(own, starts.shell) {
                None => {}
                Some(Place::Inside(dir)) => {
                    starts.dirs.insert(dir.clone());
                    starts.start = dir;
                }
                Some(Place::Unknown) => {
                    let shell = starts.shell.unwrap_or(BASH_WITHOUT_ERREXIT);
                    let read = unquote(own, shell.windows).unwrap_or(own.clone());
                    self.unplaced.insert(quoted(&self.rules.rooted(&read)));
                }
            }
        }
        // A step's name is a label, not a command, and its vouch a reason.
        for (key, item) in map {
            match (key.as_str(), item) {
                ("name", _) => {}
                ("vouch", _) if self.depth == 1 && map.contains_key("run") => {}
                // A script: only these run in the step's shell, where a move matters.
                ("run" | "command", Value::String(script)) => {
                    self.text(script, &starts, true);
                    self.notes_runner_env_file(&starts.start, &starts.dirs, script);
                }
                _ => self.value(item, &starts)?,
            }
        }
        self.compose_step_restore(compose_before);
        Ok(())
    }
}
