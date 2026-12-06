//! Local actions: `uses: ./path` depends on every file in the action's directory.

use super::Walk;
use crate::inputs::paths::project_path;
use anyhow::Result;
use serde_json::{Map, Value};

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
        let dir = root.join(&relative);
        if !dir.is_dir() {
            return Ok(());
        }
        for entry in walkdir::WalkDir::new(&dir).sort_by_file_name() {
            let entry = entry?;
            if entry.file_type().is_file() {
                let path = entry.path().strip_prefix(root)?;
                self.files.insert(path.to_string_lossy().replace('\\', "/"));
            }
        }
        Ok(())
    }
}
