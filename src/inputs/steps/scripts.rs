//! The scripts a step runs by path (#622): the strict reader notes each (`Placed::Script`,
//! `Placed::Ran`), and the step walk checks it from every directory the command may run in.
//!
//! A script is placed only when the job's hash reads it, as git's listing says: a tracked file
//! (or one not yet committed that git doesn't ignore, as hashing reads it everywhere), or a path
//! through a tracked link or a submodule, which the walk follows and hashes. What the local disk
//! holds never decides, so every machine generates the same config. Anything else came from
//! outside the commit (a cache, the image, a download) and makes the job always run. Two
//! exceptions: a path under a `node_modules` an earlier install filled from a lockfile, which is
//! then hashed (`./node_modules/.bin/eslint` after `npm ci`), and a path under the directory a
//! same-run artifact from a needed job downloads into, whose hash is in this one's.

use super::Walk;
use std::path::Path;

impl Walk<'_> {
    /// Why `path`, a script a command in `dir` runs, makes the job always run, if it does. A
    /// backslash may be part of the name (bash) or a separator (Windows): each reading must be
    /// placed.
    pub(super) fn script_out(&mut self, dir: &str, path: &str) -> Option<String> {
        let readings = match path.starts_with('~') {
            true => Vec::new(),
            false => crate::inputs::paths::resolve_each(dir, path),
        };
        if readings.is_empty() || crate::inputs::paths::resolve(dir, path).is_none() {
            return Some(format!(
                "`{path}`, a script the step runs, is outside the project"
            ));
        }
        // A walk without the checkout can't tell; the one with it decides.
        let root = self.root?;
        for relative in readings {
            // Under a checkout path (`checkout: { path: app }`), the step runs from the workspace
            // and `app/src/x.sh` is the project's `src/x.sh`.
            let relative = match &self.checkout {
                Some(checkout) => (relative.strip_prefix(&format!("{checkout}/")))
                    .map_or(relative.clone(), str::to_string),
                None => relative,
            };
            if !self.script_placed(root, &relative) {
                return Some(format!(
                    "`{path}`, a script the step runs, isn't a file the job's hash reads: git \
                     doesn't track it, so CI's checkout has it only from outside the commit"
                ));
            }
        }
        None
    }

    /// Why the `jq` program file `path`, read by a command run in `dir`, makes the job always run
    /// (#1096): it's outside the project, a file the job's hash doesn't read, or text that may
    /// load a module (`import`, `include`, `modulemeta`), which cigen doesn't follow.
    pub(super) fn jq_program_out(&mut self, dir: &str, path: &str) -> Option<String> {
        let readings = match path.starts_with('~') {
            true => Vec::new(),
            false => crate::inputs::paths::resolve_each(dir, path),
        };
        if readings.is_empty() || crate::inputs::paths::resolve(dir, path).is_none() {
            return Some(format!(
                "`{path}`, a jq program the step reads, is outside the project"
            ));
        }
        // A walk without the checkout can't tell; the one with it decides.
        let root = self.root?;
        for relative in readings {
            let relative = match &self.checkout {
                Some(checkout) => (relative.strip_prefix(&format!("{checkout}/")))
                    .map_or(relative.clone(), str::to_string),
                None => relative,
            };
            if !hashed(root, &relative) {
                return Some(format!(
                    "`{path}`, a jq program the step reads, isn't a file the job's hash reads"
                ));
            }
            // An unreadable or non-UTF-8 file refuses, like one that loads a module.
            let text = crate::tree::read_to_string(root, std::path::Path::new(&relative))
                .ok()
                .flatten();
            if text.is_none_or(|text| crate::inputs::paths::loads_module(&text)) {
                return Some(format!(
                    "`{path}`, a jq program the step reads, may load a module (`import`, \
                     `include` or `modulemeta`), which cigen doesn't follow"
                ));
            }
        }
        None
    }

    /// Whether `relative` is a script the job's hash reads, or one an earlier step put there from
    /// what it does (a needed job's artifact, an install).
    fn script_placed(&mut self, root: &Path, relative: &str) -> bool {
        if hashed(root, relative) {
            return true;
        }
        // A file a needed job uploaded and this job downloaded: that job's hash, which is in this
        // one's, fixes it. Only the uploaded file itself, or a path under the directory an
        // uploaded directory lands in: anything else may have come from a cache.
        let under = |dir: &String| relative.starts_with(dir.as_str());
        if self.artifact_files.borrow().contains(relative)
            || self.artifact_dirs.borrow().iter().any(under)
        {
            return true;
        }
        if let Some(lockfiles) = self.installed_lockfiles(root, relative) {
            self.files.extend(lockfiles);
            return true;
        }
        false
    }
}

/// Whether the job's hash reads `relative` from `root`, as git's listing says.
fn hashed(root: &Path, relative: &str) -> bool {
    let path = Path::new(relative);
    use crate::tree::Entry;
    // An error is taken as no file the hash reads: the job runs.
    if matches!(
        crate::tree::entry(root, path),
        Ok(Entry::File { .. } | Entry::Untracked | Entry::Disk)
    ) {
        return true;
    }
    (path.ancestors().skip(1))
        .filter(|parent| !parent.as_os_str().is_empty())
        .any(|parent| matches!(crate::tree::entry(root, parent), Ok(Entry::File { .. })))
}
