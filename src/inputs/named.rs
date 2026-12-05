//! Files a job's steps name, and the actions they use from the repository.
//!
//! A local action is part of the job: `uses: ./path` (from the workspace, which is the project
//! once checked out) and `uses: $/path` (the workflow's own repository at the running commit)
//! bring every file in the action's directory, and its `action.yml` is read in turn for the files
//! and local actions its steps name. A `uses:` that could name something in the repository but
//! that cigen can't place (a directory that isn't there, a path that leaves the project, a form it
//! doesn't know) makes the job unhashable, so it always runs: passing it through unhashed would
//! let an edit to the action skip the job.

use super::{project_path, words};
use anyhow::Result;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What a job's steps name, collected by [`Named::walk`].
pub(super) struct Named<'a> {
    root: &'a Path,
    /// Files relative to `root`
    pub files: BTreeSet<String>,
    /// Why the job can't be hashed, for each thing that makes it so
    pub unhashable: Vec<String>,
    /// Action directories already read, so actions that use each other end
    visited: BTreeSet<PathBuf>,
}

impl<'a> Named<'a> {
    pub fn new(root: &'a Path) -> Self {
        Self {
            root,
            files: BTreeSet::new(),
            unhashable: Vec::new(),
            visited: BTreeSet::new(),
        }
    }

    /// Adds every project file a string in `value` names, and every local action it uses.
    pub fn walk(&mut self, value: &Value) -> Result<()> {
        match value {
            Value::String(text) => {
                for word in words(text) {
                    let Some(relative) = project_path(word) else {
                        continue;
                    };
                    if self.root.join(&relative).is_file() {
                        self.files.insert(relative);
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.walk(item)?;
                }
            }
            Value::Object(map) => {
                self.action(map)?;
                for item in map.values() {
                    self.walk(item)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn cannot(&mut self, uses: &str, why: &str) {
        self.unhashable.push(format!(
            "`uses: {uses}` {why}, so cigen can't hash what it runs"
        ));
    }

    /// The action a step's `uses:` names, when it's in the repository.
    fn action(&mut self, map: &Map<String, Value>) -> Result<()> {
        let Some(Value::String(uses)) = map.get("uses") else {
            return Ok(());
        };
        let uses = uses.trim();
        let relative = if let Some(rest) = uses.strip_prefix("./") {
            match project_path(rest) {
                Some(relative) => relative,
                None => {
                    self.cannot(
                        uses,
                        "names a directory outside the project, or the whole project",
                    );
                    return Ok(());
                }
            }
        } else if let Some(rest) = uses.strip_prefix("$/") {
            match self.in_repository(rest) {
                Some(relative) => relative,
                None => {
                    self.cannot(
                        uses,
                        "names a directory outside the project, or the whole repository",
                    );
                    return Ok(());
                }
            }
        } else if uses.starts_with("docker://") || is_remote(uses) {
            return Ok(());
        } else {
            self.cannot(uses, "is a form cigen doesn't know");
            return Ok(());
        };
        self.directory(uses, &relative)
    }

    /// A `$/` path, relative to the repository root, as a path relative to the project root.
    /// None when it leaves the project or names the whole repository.
    fn in_repository(&self, rest: &str) -> Option<String> {
        let rest = project_path(rest)?;
        let project = std::fs::canonicalize(self.root).ok()?;
        let repository = crate::git::repository_root(self.root).unwrap_or_else(|| project.clone());
        let relative = repository
            .join(rest)
            .strip_prefix(&project)
            .ok()?
            .to_path_buf();
        project_path(relative.to_str()?)
    }

    /// Every file in the action directory `relative`, and what its `action.yml` names.
    fn directory(&mut self, uses: &str, relative: &str) -> Result<()> {
        let dir = self.root.join(relative);
        if !dir.is_dir() {
            self.cannot(uses, "names a directory that isn't in the project");
            return Ok(());
        }
        if !self.visited.insert(dir.clone()) {
            return Ok(());
        }
        for entry in walkdir::WalkDir::new(&dir).sort_by_file_name() {
            let entry = entry?;
            if entry.file_type().is_file() {
                let path = entry.path().strip_prefix(self.root)?;
                self.files.insert(path.to_string_lossy().replace('\\', "/"));
            }
        }
        let Some(text) = ["action.yml", "action.yaml"]
            .iter()
            .find_map(|name| std::fs::read_to_string(dir.join(name)).ok())
        else {
            self.cannot(uses, "names a directory with no action.yml");
            return Ok(());
        };
        if ["action_path }}/..", "ACTION_PATH/..", "ACTION_PATH}/.."]
            .iter()
            .any(|escape| text.contains(escape))
        {
            self.cannot(uses, "reaches outside its directory from its action path");
            return Ok(());
        }
        let Ok(action) = serde_yaml::from_str::<serde_yaml::Value>(&text) else {
            self.cannot(uses, "has an action.yml that isn't valid YAML");
            return Ok(());
        };
        let runs = serde_json::to_value(action.get("runs").cloned().unwrap_or_default())?;
        self.walk(&runs)
    }
}

/// `owner/repo@ref` or `owner/repo/path@ref`: an action from another repository.
fn is_remote(uses: &str) -> bool {
    let Some((name, version)) = uses.split_once('@') else {
        return false;
    };
    !version.is_empty()
        && name.split('/').count() >= 2
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != ".." && part != "$")
}
