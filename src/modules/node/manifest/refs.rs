//! One manifest's references, resolved and hashed (see `mod.rs`).
use super::State;
use super::spec::{Local, locals};
use crate::modules::in_path;
use crate::modules::node::custom::resolve;
use crate::modules::paths::{anchored, dirs_up};
use anyhow::Result;
use serde_json::Value as Json;
use serde_yaml::Value as Yaml;

/// One manifest's references: its folder (its paths are relative to it), and whether it's
/// strict.
pub(super) struct Refs<'a, 'b> {
    pub(super) state: &'b mut State<'a>,
    pub(super) dir: &'b str,
    pub(super) manifest: &'b str,
    pub(super) strict: bool,
}

impl Refs<'_, '_> {
    fn spec(&mut self, key: &str, spec: &str) -> Result<()> {
        match locals(spec) {
            Ok(found) => {
                for local in found {
                    self.local(key, local)?;
                }
            }
            Err(why) => self.problem(format!(
                "`{key}: {spec}` in `{}`, which cigen can't read ({why})",
                self.manifest
            )),
        }
        Ok(())
    }

    fn problem(&mut self, problem: String) {
        if self.strict {
            self.state.problems.insert(problem);
        }
    }

    /// `path` resolved from the manifest's folder, or `None` for a lenient manifest's path
    /// outside the project.
    fn resolve(&self, path: &str, key: &str) -> Result<Option<String>> {
        self.resolve_from(self.dir, path, key)
    }

    fn resolve_from(&self, base: &str, path: &str, key: &str) -> Result<Option<String>> {
        match resolve(base, path, key, self.manifest) {
            Ok(path) => Ok(Some(path)),
            Err(error) if self.strict => Err(error),
            Err(_) => Ok(None),
        }
    }

    fn local(&mut self, key: &str, local: Local) -> Result<()> {
        let resolved = match &local {
            Local::Copied(path) | Local::File(path) => {
                self.resolve(path, key)?.into_iter().collect()
            }
            Local::Linked(path) => match self.resolve(path, key)? {
                Some(dir) => {
                    if let Some(real) = self.through_links(&dir)? {
                        self.follow(&real)?;
                    }
                    vec![in_path(&dir, "package.json")]
                }
                None => Vec::new(),
            },
            // The project's root is where Yarn finds its lockfile, which may be any folder above
            // the manifest: each is hashed, erring towards running.
            Local::FromProjectRoot(path) => {
                let mut candidates = Vec::new();
                for dir in dirs_up(self.dir) {
                    candidates.extend(self.resolve_from(&dir, path, key)?);
                }
                candidates
            }
        };
        // Each through the tracked links on its way; one a link takes out of the project can't
        // be hashed (`links`).
        let mut candidates = Vec::new();
        for path in &resolved {
            match self.through_links(path)? {
                Some(real) => candidates.push(real),
                None => {
                    self.problem(format!(
                        "`{path}`, which `{key}` in `{}` names, is reached through a symbolic link that leaves the project, so cigen can't hash it",
                        self.manifest
                    ));
                    return Ok(());
                }
            }
        }
        if let Local::Copied(_) = local
            && let Some(path) = candidates.first()
        {
            let path = path.clone();
            self.follow(&path)?;
        }
        let mut tracked = false;
        for path in &candidates {
            // The project root itself: everything in it.
            let pattern = if path == "." {
                "**".to_string()
            } else {
                anchored(".", path)
            };
            tracked |= !crate::pathspec::list_files(self.state.root, &pattern)?.is_empty();
            self.state.patterns.insert(pattern);
        }
        if !tracked
            && matches!(local, Local::Copied(_) | Local::Linked(_))
            && let Some(path) = candidates.first()
            && let Some(member) = self.enclosing_member(path)?
        {
            self.state.patterns.insert(anchored(".", &member));
            return Ok(());
        }
        if !tracked && let Some(path) = candidates.first() {
            self.problem(format!(
                "`{path}`, which `{key}` in `{}` names, isn't a file git tracks, so cigen can't hash it",
                self.manifest
            ));
        }
        Ok(())
    }

    /// The nearest workspace member above `path` (a folder git doesn't track, or a file in one)
    /// whose `package.json` git tracks. What the install finds in such a folder is a build of
    /// that member, which the job's steps make from the member's tracked files: so those files
    /// are what to hash. `None` when no listed member holds it, and the job can't skip.
    fn enclosing_member(&self, path: &str) -> Result<Option<String>> {
        let mut dir = path;
        while let Some((parent, _)) = dir.rsplit_once('/') {
            dir = parent;
            if self.state.members.contains(dir)
                && !crate::pathspec::list_files(self.state.root, &in_path(dir, "package.json"))?
                    .is_empty()
            {
                return Ok(Some(dir.to_string()));
            }
        }
        Ok(None)
    }

    /// A local package's own manifest, read as strictly as the one that points at it.
    fn follow(&mut self, path: &str) -> Result<()> {
        if crate::tree::is_dir(self.state.root, std::path::Path::new(path))? {
            self.state
                .queue
                .push((in_path(path, "package.json"), self.strict));
        }
        Ok(())
    }

    /// Every spec in a nested object (npm's `overrides`, pnpm's catalogs).
    pub(super) fn specs_in_json(&mut self, key: &str, value: &Json) -> Result<()> {
        match value {
            Json::String(spec) => self.spec(key, spec),
            Json::Object(entries) => {
                for (name, value) in entries {
                    self.specs_in_json(&format!("{key}.{name}"), value)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub(super) fn specs_in_yaml(&mut self, key: &str, value: &Yaml) -> Result<()> {
        match value {
            Yaml::String(spec) => self.spec(key, spec),
            Yaml::Mapping(entries) => {
                for (name, value) in entries {
                    let name = name.as_str().unwrap_or_default();
                    self.specs_in_yaml(&format!("{key}.{name}"), value)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// `patchedDependencies`: package to patch file.
    pub(super) fn patches(
        &mut self,
        key: &str,
        entries: impl Iterator<Item = (String, String)>,
    ) -> Result<()> {
        for (name, path) in entries {
            self.local(&format!("{key}.{name}"), Local::File(path))?;
        }
        Ok(())
    }
}
