//! A local action's directory: every file and link in it, and what its `action.yml` names.

use super::{Named, action, escape};
use anyhow::Result;

impl Named<'_> {
    /// Every file and link in the action directory `relative`, and what its `action.yml` names.
    pub(super) fn directory(&mut self, uses: &str, relative: &str) -> Result<()> {
        let dir = self.root.join(relative);
        if !dir.is_dir() {
            self.cannot(uses, "names a directory that isn't in the project");
            return Ok(());
        }
        if !self.visited.insert(dir.clone()) {
            return Ok(());
        }
        let repository = self.repository();
        for entry in walkdir::WalkDir::new(&dir).sort_by_file_name() {
            let entry = entry?;
            let kind = entry.file_type();
            if !kind.is_file() && !kind.is_symlink() {
                continue;
            }
            // A link is hashed by its text and what it reaches, file or directory, as long as
            // that's in the repository.
            if kind.is_symlink() {
                match std::fs::canonicalize(entry.path()) {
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
            let path = entry.path().strip_prefix(self.root)?;
            self.files.insert(path.to_string_lossy().replace('\\', "/"));
        }
        let read = ["action.yml", "action.yaml"].iter().find_map(|name| {
            let text = std::fs::read_to_string(dir.join(name)).ok()?;
            Some((*name, text))
        });
        let Some((name, text)) = read else {
            // A directory with a Dockerfile and no metadata builds it: every file is hashed.
            if !dir.join("Dockerfile").is_file() {
                self.cannot(uses, "names a directory with no action.yml");
            } else if let Some(why) = escape::files_escape(&dir, "")? {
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
        if let Some(why) = escape::files_escape(&dir, name)? {
            self.cannot(uses, &why);
            return Ok(());
        }
        match runs.get("steps") {
            Some(steps) => self.steps(steps)?,
            None => self.strings(&runs),
        }
        Ok(())
    }
}
