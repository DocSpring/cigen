//! cigen's answers to `repo.read`, `repo.exists` and `repo.glob`: the files git tracks, the
//! evaluator's only way out of its sandbox.
//!
//! Untracked and ignored files are invisible, so a laptop with build output, `node_modules` or
//! a local `.env` generates what CI generates. Content comes through the tree reader that
//! hashing uses, so a sparse or blobless checkout reads a file it left out from git. Paths are
//! from the project (the directory that holds `.cigen/`); one that leaves it, an absolute path
//! and a tracked link are refused.

use crate::tree::{self, Entry};
use anyhow::{Context, Result, bail};
use std::path::{Component, Path, PathBuf};

pub(super) fn read(project: &Path, path: &str) -> Result<String> {
    let rel = relative(path)?;
    if !tracked(project, &rel, path)? {
        bail!(
            "`repo.read(\"{path}\")`: git doesn't track it. Only tracked files count, so \
             generation matches CI's checkout: `git add` it"
        );
    }
    let bytes = tree::read(project, &rel)?
        .with_context(|| format!("`repo.read(\"{path}\")`: it isn't a file"))?;
    String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("`repo.read(\"{path}\")`: not UTF-8"))
}

pub(super) fn exists(project: &Path, path: &str) -> Result<bool> {
    tracked(project, &relative(path)?, path)
}

pub(super) fn glob(project: &Path, pattern: &str) -> Result<Vec<String>> {
    crate::pathspec::check_pattern(pattern)?;
    let files =
        crate::pathspec::list_tracked(project, pattern)?.with_context(|| outside_git(project))?;
    Ok(files
        .iter()
        .map(|file| crate::pathspec::slash(file))
        .collect())
}

/// Whether git tracks a file (not a link) at `rel`.
fn tracked(project: &Path, rel: &Path, shown: &str) -> Result<bool> {
    match tree::entry(project, rel)? {
        Entry::File { .. } => {
            if tree::is_link(project, rel)? {
                bail!("`{shown}` is a link: name the file it points to");
            }
            Ok(true)
        }
        Entry::Disk => bail!(outside_git(project)),
        Entry::Dir | Entry::Untracked | Entry::Ignored => Ok(false),
    }
}

fn outside_git(project: &Path) -> String {
    format!(
        "`repo` reads the files git tracks, and {} isn't in a git repository",
        project.display()
    )
}

/// `path` as a path inside the project.
fn relative(path: &str) -> Result<PathBuf> {
    let mut rel = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(part) => rel.push(part),
            Component::CurDir => {}
            Component::ParentDir if rel.pop() => {}
            _ => bail!("`{path}` leaves the project: name a path inside it, from its top"),
        }
    }
    if rel.as_os_str().is_empty() {
        bail!("`{path}` names no file");
    }
    Ok(rel)
}
