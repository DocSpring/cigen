//! A local action's directory: every file and link in it, and what its `action.yml` names.

use super::{Named, action, escape};
use anyhow::Result;
use std::path::Path;

impl Named<'_> {
    /// Every file and link in the action directory `relative`, and what its `action.yml` names.
    pub(super) fn directory(&mut self, uses: &str, relative: &str) -> Result<()> {
        let dir = self.root.join(relative);
        if !crate::tree::is_dir(self.root, Path::new(relative))? {
            self.cannot(uses, "names a directory that isn't in the project");
            return Ok(());
        }
        if !self.visited.insert(dir.clone()) {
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
            } else {
                self.docker_images(uses, relative, "Dockerfile")?;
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
        // A Docker action runs an image: one it names, or the one its Dockerfile builds on.
        if runs.get("using").and_then(|using| using.as_str()) == Some("docker")
            && let Some(image) = runs.get("image").and_then(|image| image.as_str())
        {
            match image.strip_prefix("docker://") {
                Some(reference) => {
                    self.images.insert(reference.to_string());
                }
                None => self.docker_images(uses, relative, image)?,
            }
        }
        match runs.get("steps") {
            Some(steps) => self.steps(steps)?,
            None => self.strings(&runs)?,
        }
        Ok(())
    }

    /// The images the Docker action `uses` (in `relative`) builds its Dockerfile `file` from
    /// (known problem 44): each looked up by digest, as a step's own build's are (#808), so a
    /// moved tag reruns the job. One cigen can't read makes the job unhashable.
    fn docker_images(&mut self, uses: &str, relative: &str, file: &str) -> Result<()> {
        let path = Path::new(relative).join(file.trim_start_matches("./"));
        let shown = path.to_string_lossy().replace('\\', "/");
        let Some(text) = crate::tree::read_to_string(self.root, &path)? else {
            self.cannot(uses, "names a Dockerfile that isn't in its directory");
            return Ok(());
        };
        for found in crate::inputs::steps::dockerfile_references(&text, &shown) {
            match found {
                Ok(reference) => {
                    self.images.insert(reference);
                }
                Err(why) => self.cannot(uses, &format!("builds on {why}")),
            }
        }
        Ok(())
    }
}
