//! Local actions: `uses: ./path` depends on every file in the action's directory.

use super::Walk;
use crate::inputs::paths::project_path;
use anyhow::Result;
use serde_json::{Map, Value};
use std::path::Path;

impl Walk<'_> {
    /// `uses: ./path/to/action` depends on every file in the action's directory.
    pub(super) fn local_action(&mut self, map: &Map<String, Value>) -> Result<()> {
        let Some(root) = self.root else {
            return Ok(());
        };
        let Some(Value::String(uses)) = map.get("uses") else {
            return Ok(());
        };
        let Some(relative) = uses.strip_prefix("./").and_then(project_path) else {
            return Ok(());
        };
        // An action in a submodule counts by its pin, checked out or not.
        if let Some(submodule) = self.submodule_holding(&relative) {
            self.files.insert(submodule);
            return Ok(());
        }
        if !crate::tree::is_dir(root, Path::new(&relative))? {
            return Ok(());
        }
        for path in crate::tree::files_under(root, Path::new(&relative))? {
            self.files.insert(crate::pathspec::slash(&path));
        }
        self.action_runs_written(root, &relative)?;
        self.notes_action_env_file(root, &relative);
        Ok(())
    }

    /// A composite action's `run:` steps after earlier steps of the job wrote files (#500): one
    /// that names a file they wrote may run it, and after a write cigen can't name, any may.
    fn action_runs_written(&mut self, root: &Path, relative: &str) -> Result<()> {
        // After a script wrote an environment file, any of its steps may run with a `PATH` cigen
        // didn't see (#529).
        let (names, unnamed) = {
            let carried = self.outside_written.borrow();
            (carried.names.clone(), carried.unnamed || carried.env_file)
        };
        if names.is_empty() && !unnamed {
            return Ok(());
        }
        let mut text = None;
        for name in ["action.yml", "action.yaml"] {
            text = crate::tree::read_to_string(root, &Path::new(relative).join(name))?;
            if text.is_some() {
                break;
            }
        }
        let metadata: serde_yaml::Value = text
            .and_then(|text| serde_yaml::from_str(&text).ok())
            .unwrap_or_default();
        let runs: Vec<&str> = metadata
            .get("runs")
            .and_then(|runs| runs.get("steps"))
            .and_then(serde_yaml::Value::as_sequence)
            .into_iter()
            .flatten()
            .filter_map(|step| step.get("run").and_then(serde_yaml::Value::as_str))
            .collect();
        let names_one = |run: &&str| {
            run.split(|c: char| c.is_whitespace() || ";&|<>()=:,\"'`$".contains(c))
                .flat_map(|part| part.split('/'))
                .any(|part| names.iter().any(|name| name == part))
        };
        if (unnamed && !runs.is_empty()) || runs.iter().any(names_one) {
            self.unplaced.insert(format!(
                "a local action (`./{relative}`) whose steps may run a file an earlier step wrote"
            ));
        }
        Ok(())
    }
}
