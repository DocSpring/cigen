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
//! not placed in the action's directory, and a file of the action that computes a path (see `action::escapes` and
//! `action::file_escapes`). Paths a step computes at run time without naming the action path,
//! and absolute workspace paths, aren't followed (STATUS.md, known problem 41).

mod action;
mod directory;
mod escape;
mod in_steps;
pub(super) use in_steps::in_steps;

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
    /// Actions from other repositories as written (`owner/repo[/path]@ref`), whose files at
    /// their commit may name an image to look up (#851), each with the inputs its step gives
    /// (`FloatingPin::given`, #937 review)
    pub remote: BTreeSet<(String, crate::hashing::floating::ActionInputs)>,
    /// Action directories already read, so actions that use each other end
    visited: BTreeSet<PathBuf>,
    /// Where the job's checkout puts the project (`checkout: { path: src }`), so `./src/x` is
    /// the project's `x` ([`super::checkout_path`], #693)
    pub checkout: Option<String>,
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
            remote: BTreeSet::new(),
            visited: BTreeSet::new(),
            checkout: None,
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
                            self.strings(item)?;
                        }
                        Value::Object(step) => {
                            self.action(step)?;
                            self.strings(item)?;
                        }
                        _ => self.strings(item)?,
                    }
                }
            }
            other => self.strings(other)?,
        }
        Ok(())
    }

    /// Every project file a string in `value` names. A `uses:` counts only as a step's own key
    /// (see [`Named::steps`]), never inside `with:` or `env:`.
    fn strings(&mut self, value: &Value) -> Result<()> {
        match value {
            Value::String(text) => {
                for word in words(text) {
                    let Some(relative) = project_path(word) else {
                        continue;
                    };
                    // A file inside a submodule counts by the submodule's pin, as git tracks it,
                    // whether the submodule is checked out or not.
                    // A path through a link inside the project is the file it leads to, named the
                    // same in a full checkout and a sparse one (`real_path`).
                    let relative = super::real_path(self.root, &relative).unwrap_or(relative);
                    if let Some(submodule) = self.submodule_holding(&relative) {
                        self.files.insert(submodule.clone());
                    } else if crate::tree::is_file(self.root, Path::new(&relative))? {
                        self.files.insert(relative);
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.strings(item)?;
                }
            }
            Value::Object(map) => {
                for item in map.values() {
                    self.strings(item)?;
                }
            }
            _ => {}
        }
        Ok(())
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
        // to (through the checkout's `path`), `$/` from the repository itself.
        let mapped = super::checkout_path::in_checkout(uses, self.checkout.as_deref());
        let rest = (mapped.strip_prefix("./")).or_else(|| uses.strip_prefix("$/"));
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
                    self.remote.insert((uses.to_string(), given(step)));
                    return Ok(());
                }
                None => {
                    self.cannot(uses, "is a form cigen doesn't know");
                    return Ok(());
                }
            },
        };
        // Through a link inside the project (`acts/check`, `acts -> .github/actions`), the
        // directory it leads to: named the same in a full checkout and a sparse one, which may
        // have left the link out of the disk.
        let relative = super::real_path(self.root, &relative).unwrap_or(relative);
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
        let project = std::fs::canonicalize(self.root).ok()?; // tree: the project root itself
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
        // tree: the project root itself
        let project = std::fs::canonicalize(self.root).unwrap_or_else(|_| self.root.into());
        crate::git::repository_root(self.root).unwrap_or(project)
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

/// The inputs `step` gives its action in `with:`, by lower-cased name (inputs aren't case
/// sensitive): a literal's text, or `None` for an expression, whose value cigen can't see.
fn given(step: &Map<String, Value>) -> crate::hashing::floating::ActionInputs {
    let with = step.get("with").and_then(Value::as_object);
    (with.into_iter().flatten())
        .map(|(name, value)| {
            let literal = match value {
                Value::String(text) if !text.contains("${{") => Some(text.clone()),
                Value::Bool(_) | Value::Number(_) => Some(value.to_string()),
                _ => None,
            };
            (name.to_ascii_lowercase(), literal)
        })
        .collect()
}
