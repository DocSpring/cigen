//! Files a job's steps name, and the actions they use from the repository.
//!
//! A local action is part of the job: `uses: ./path` (from the workspace, the repository's root
//! once checked out) and `uses: $/path` (the workflow's own repository at the running commit)
//! bring every file in the action's directory, symbolic links included (hashed by where they
//! point and what they reach), and its `action.yml` is read in turn for the files and local
//! actions its steps name. These make the job unhashable, so it always runs: a `uses:` cigen
//! can't place (a directory that isn't there, a path that leaves the project, a form it doesn't
//! know), a link that leads out of the repository or nowhere, a JavaScript or Docker action's
//! script or Dockerfile outside its directory, any use of the action path but a literal file
//! under it, and a file of the action that computes a path (see `action::escapes` and
//! `action::file_escapes`). Paths a step computes at run time without naming the action path,
//! and absolute workspace paths, aren't followed (STATUS.md, known problem 41).

mod action;
mod escape;

use super::{project_path, words};
use anyhow::Result;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What a job's steps name, collected by [`Named::steps`].
pub(super) struct Named<'a> {
    root: &'a Path,
    /// The project's submodules, relative to `root`
    submodules: Vec<String>,
    /// Files relative to `root`
    pub files: BTreeSet<String>,
    /// Why the job can't be hashed, for each thing that makes it so
    pub unhashable: Vec<String>,
    /// Actions from other repositories by tag or branch (`owner/repo@ref`), which resolve to
    /// the commit their ref points to (`floating::action_key`)
    pub actions: BTreeSet<String>,
    /// Images steps run by `uses: docker://…`, which resolve to the digest their tag points to
    pub images: BTreeSet<String>,
    /// Action directories already read, so actions that use each other end
    visited: BTreeSet<PathBuf>,
}

impl<'a> Named<'a> {
    pub fn new(root: &'a Path, submodules: Vec<String>) -> Self {
        Self {
            root,
            submodules,
            files: BTreeSet::new(),
            unhashable: Vec::new(),
            actions: BTreeSet::new(),
            images: BTreeSet::new(),
            visited: BTreeSet::new(),
        }
    }

    /// A list of steps, those in `parallel:` groups included: each one's local action, and every
    /// project file a string in it names.
    pub fn steps(&mut self, steps: &Value) -> Result<()> {
        match steps {
            Value::Array(items) => {
                for item in items {
                    match item {
                        // A `parallel:` group is a list of steps run at once: each is a step
                        // like any other, its `uses:` included.
                        Value::Object(step) if step.contains_key("parallel") => {
                            self.steps(&step["parallel"])?;
                            self.strings(item);
                        }
                        Value::Object(step) => {
                            self.action(step)?;
                            self.strings(item);
                        }
                        _ => self.strings(item),
                    }
                }
            }
            other => self.strings(other),
        }
        Ok(())
    }

    /// Every project file a string in `value` names. A `uses:` counts only as a step's own key
    /// (see [`Named::steps`]), never inside `with:` or `env:`.
    fn strings(&mut self, value: &Value) {
        match value {
            Value::String(text) => {
                for word in words(text) {
                    let Some(relative) = project_path(word) else {
                        continue;
                    };
                    // A file inside a submodule counts by the submodule's pin, as git tracks it,
                    // whether the submodule is checked out or not.
                    if let Some(submodule) = self.submodule_holding(&relative) {
                        self.files.insert(submodule.clone());
                    } else if self.root.join(&relative).is_file() {
                        self.files.insert(relative);
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|item| self.strings(item)),
            Value::Object(map) => map.values().for_each(|item| self.strings(item)),
            _ => {}
        }
    }

    /// The submodule `relative` is, or is inside, if any.
    fn submodule_holding(&self, relative: &str) -> Option<&String> {
        self.submodules.iter().find(|submodule| {
            relative
                .strip_prefix(submodule.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    }

    /// Adds the files outside a local action that it reaches through its action path (git paths
    /// from the project root); the submodule holding one stands for it.
    fn reached(&mut self, files: &[String]) {
        for file in files {
            match self.submodule_holding(file) {
                Some(submodule) => self.files.insert(submodule.clone()),
                None => self.files.insert(file.clone()),
            };
        }
    }

    fn cannot(&mut self, uses: &str, why: &str) {
        self.unhashable.push(format!(
            "`uses: {uses}` {why}, so cigen can't hash what it runs"
        ));
    }

    /// The action a step's `uses:` names, when it's in the repository.
    fn action(&mut self, step: &Map<String, Value>) -> Result<()> {
        let Some(Value::String(uses)) = step.get("uses") else {
            return Ok(());
        };
        let uses = uses.trim();
        // Both resolve against the repository's root: `./` from the workspace it's checked out
        // to, `$/` from the repository itself.
        let rest = uses.strip_prefix("./").or_else(|| uses.strip_prefix("$/"));
        let relative = match rest {
            // A value passed to a local action that names the action path may be run as code in
            // it (`${{ inputs.cmd }}`), where it reads as that action's directory.
            Some(_)
                if ["with", "env"]
                    .iter()
                    .any(|key| step.get(*key).is_some_and(action::mentions)) =>
            {
                self.cannot(
                    uses,
                    "is passed the action path in `with:` or `env:`, which it may run as code",
                );
                return Ok(());
            }
            Some(rest) => match self.in_repository(rest) {
                Some(relative) => relative,
                None => {
                    self.cannot(
                        uses,
                        "names a directory outside the project, or the whole repository",
                    );
                    return Ok(());
                }
            },
            None => match uses.strip_prefix("docker://") {
                Some(image) => {
                    self.images.insert(image.to_string());
                    return Ok(());
                }
                None if is_remote(uses) => {
                    // A full commit is exact, and its text is hashed with the step.
                    self.actions
                        .extend(crate::hashing::floating::action_key(uses));
                    return Ok(());
                }
                None => {
                    self.cannot(uses, "is a form cigen doesn't know");
                    return Ok(());
                }
            },
        };
        // An action in a submodule counts by its pin, checked out or not.
        if let Some(submodule) = self.submodule_holding(&relative) {
            self.files.insert(submodule.clone());
            return Ok(());
        }
        self.directory(uses, &relative)
    }

    /// A path relative to the repository root, as a path relative to the project root. None
    /// when it leaves the project or names the whole repository.
    fn in_repository(&self, rest: &str) -> Option<String> {
        let rest = project_path(rest)?;
        let project = std::fs::canonicalize(self.root).ok()?;
        let relative = self
            .repository()
            .join(rest)
            .strip_prefix(&project)
            .ok()?
            .to_path_buf();
        project_path(relative.to_str()?)
    }

    /// The repository holding the project, or the project itself outside git.
    fn repository(&self) -> PathBuf {
        let project = std::fs::canonicalize(self.root).unwrap_or_else(|_| self.root.into());
        crate::git::repository_root(self.root).unwrap_or(project)
    }

    /// Every file and link in the action directory `relative`, and what its `action.yml` names.
    fn directory(&mut self, uses: &str, relative: &str) -> Result<()> {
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
            } else if let Some(why) = escape::files_escape(&dir, "", false)? {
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
        self.reached(&reached.files);
        let runs = metadata.get("runs").cloned().unwrap_or_default();
        if let Some(why) = action::runs_unhashable(&runs) {
            self.cannot(uses, why);
            return Ok(());
        }
        if let Some(why) = escape::files_escape(&dir, name, reached.moved)? {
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
