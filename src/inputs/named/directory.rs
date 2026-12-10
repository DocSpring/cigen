//! A local action's directory: every file and link in it, and what its `action.yml` names.

use super::{Named, action, escape, inputs};
use anyhow::Result;
use std::path::Path;

impl Named<'_> {
    /// Every file and link in the action directory `relative`, and what its `action.yml` names,
    /// with the inputs the call gives in `with`.
    pub(super) fn directory(
        &mut self,
        uses: &str,
        relative: &str,
        with: Option<&serde_json::Value>,
    ) -> Result<()> {
        let dir = self.root.join(relative);
        if !crate::tree::is_dir(self.root, Path::new(relative))? {
            self.cannot(uses, "names a directory that isn't in the project");
            return Ok(());
        }
        let given = with.map(serde_json::Value::to_string).unwrap_or_default();
        if !self.visited.insert((dir.clone(), given)) {
            return Ok(());
        }
        // Actions that call each other with inputs that keep changing.
        if (self.visited.iter())
            .filter(|(seen, _)| *seen == dir)
            .count()
            > 16
        {
            self.cannot(uses, "is called with different inputs more than 16 times");
            return Ok(());
        }
        let repository = self.repository();
        for path in crate::tree::files_under(self.root, Path::new(relative))? {
            let full = self.root.join(&path);
            // A link is hashed by its text and what it reaches, file or directory, as long as
            // that's in the repository.
            // tree: whether a file the tree listed is a link, and where it leads
            if full.is_symlink() {
                // tree: where a tracked link leads
                match std::fs::canonicalize(&full) {
                    Ok(target) if target.starts_with(&repository) => {}
                    Ok(_) => {
                        self.cannot(uses, "holds a link that leads out of the repository");
                        return Ok(());
                    }
                    Err(error) => {
                        let why = if error.kind() == std::io::ErrorKind::NotFound {
                            "holds a link that is dangling"
                        } else {
                            "holds a link cigen can't follow"
                        };
                        self.cannot(uses, why);
                        return Ok(());
                    }
                }
            }
            self.files.insert(path.to_string_lossy().replace('\\', "/"));
        }
        let mut read = None;
        for name in ["action.yml", "action.yaml"] {
            let file = Path::new(relative).join(name);
            if let Some(text) = crate::tree::read_to_string(self.root, &file)? {
                read = Some((name, text));
                break;
            }
        }
        let Some((name, text)) = read else {
            // A directory with a Dockerfile and no metadata builds it: every file is hashed.
            if !crate::tree::is_file(self.root, &Path::new(relative).join("Dockerfile"))? {
                self.cannot(uses, "names a directory with no action.yml");
            } else if let Some(why) = escape::files_escape(self.root, relative, "")? {
                self.cannot(uses, &why);
            }
            return Ok(());
        };
        let Ok(metadata) = serde_yaml::from_str::<serde_yaml::Value>(&text) else {
            self.cannot(uses, "has an action.yml that isn't valid YAML");
            return Ok(());
        };
        let metadata = serde_json::to_value(metadata)?;
        let reached = match action::escapes(&metadata, &dir, self.root) {
            Err(why) => {
                self.cannot(uses, why);
                return Ok(());
            }
            Ok(reached) => reached,
        };
        self.reached(&reached);
        let runs = metadata.get("runs").cloned().unwrap_or_default();
        if let Some(why) = action::runs_unhashable(&runs) {
            self.cannot(uses, why);
            return Ok(());
        }
        if let Some(why) = escape::files_escape(self.root, relative, name)? {
            self.cannot(uses, &why);
            return Ok(());
        }
        // A hook runner its steps run, from a folder and with options cigen doesn't see (#558).
        let runner = (runs.get("steps"))
            .and_then(crate::inputs::steps::hook_runners::actions::action_steps_runner);
        if let Some(why) = runner {
            self.cannot(uses, &why);
        }
        match runs.get("steps") {
            Some(steps) => match inputs::substituted(steps, &inputs::values(&metadata, with)) {
                Ok(steps) => self.steps(&steps)?,
                Err(why) => self.cannot(uses, why),
            },
            None => self.strings(&runs)?,
        }
        Ok(())
    }
}
