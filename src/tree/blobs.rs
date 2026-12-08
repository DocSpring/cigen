//! A tracked file a sparse checkout left off the disk (skip-worktree) is read from git: its mode
//! and object ID from the index, its bytes from the object store. A full clone with sparse
//! checkout has every blob already; a partial clone (`--filter=blob:none`) fetches the one it
//! lacks ([`super::fetch`]). A link is read the same way and followed, a link to another absent
//! file included, at most [`MAX_LINKS`] deep.
//!
//! Anything that can't be read this way (a blob the fetch couldn't get, a link loop, a link
//! that leaves the repository) is an [`Unreadable`] error, never "not there": a missing manifest
//! would quietly change the derived inputs. Hashing turns it into a value used once, so the job
//! runs.

use anyhow::{Context, Result, bail};
use std::path::{Component, Path, PathBuf};

/// How many links a read follows, as the kernel's limit (`MAXSYMLINKS`, 40 on Linux).
pub const MAX_LINKS: usize = 40;

/// A file planning needs that git can't give it: hashing makes the hash a value used once.
#[derive(Debug)]
pub struct Unreadable {
    pub path: String,
    pub why: String,
}

impl Unreadable {
    /// One already described in full (by a module that met it).
    pub fn message(why: String) -> Self {
        Self {
            path: String::new(),
            why,
        }
    }
}

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.path.is_empty() {
            return write!(f, "{}", self.why);
        }
        write!(f, "can't read `{}`: {}", self.path, self.why)
    }
}

impl std::error::Error for Unreadable {}

/// Whether `error` (or anything it wraps) is an [`Unreadable`].
pub fn is_unreadable(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| cause.is::<Unreadable>())
}

pub(super) fn unreadable(path: &str, why: impl Into<String>) -> anyhow::Error {
    Unreadable {
        path: path.to_string(),
        why: why.into(),
    }
    .into()
}

/// What an absent skip-worktree path is, once its links are followed.
pub enum Absent {
    /// A regular file: its blob's ID ([`read`] gets its bytes).
    File(String),
    /// Not a file: a submodule, or a link that ends at a directory or at nothing tracked.
    NotFile,
    /// A link that ends at a path the disk has, relative to the top level.
    OnDisk(PathBuf),
}

/// `rel` (relative to `dir`, a directory inside the work tree whose top level is `top`), read
/// from git and followed through links. The start is off the disk (skip-worktree), or a tracked
/// link on disk whose target isn't (`from_link`): either way the index says where it leads.
pub fn absent(top: &Path, dir: &Path, rel: &Path, from_link: bool) -> Result<Absent> {
    let start = top_relative(top, &dir.join(rel))
        .with_context(|| format!("`{}` isn't inside the repository", rel.display()))?;
    let shown = rel.display().to_string();
    let records = super::index::records(top)?;
    let mut path = start;
    for hop in 0..=MAX_LINKS {
        let full = top.join(&path);
        // tree: whether a link's target is on disk (the start is a link, or absent)
        if !(hop == 0 && from_link) && full.symlink_metadata().is_ok() {
            return Ok(Absent::OnDisk(path));
        }
        let name = path.to_str().context("a path that isn't UTF-8")?;
        let Some(record) = records.get(name) else {
            return Ok(Absent::NotFile);
        };
        if record.conflicted {
            return Err(unreadable(
                &shown,
                "it has a merge conflict, so no one version of it is the commit's",
            ));
        }
        match record.mode.as_str() {
            "100644" | "100755" => return Ok(Absent::File(record.oid.clone())),
            "120000" => {
                let target = read(top, &record.oid, &shown)?;
                let target = String::from_utf8(target)
                    .map_err(|_| unreadable(&shown, "it's a link whose target isn't UTF-8"))?;
                let parent = path.parent().unwrap_or(Path::new("")).to_path_buf();
                path = top_relative(top, &top.join(parent).join(&target)).ok_or_else(|| {
                    unreadable(
                        &shown,
                        format!("it's a link to `{target}`, outside the repository"),
                    )
                })?;
            }
            _ => return Ok(Absent::NotFile),
        }
    }
    Err(unreadable(
        &shown,
        format!("it's a link that goes through more than {MAX_LINKS} links (a loop?)"),
    ))
}

/// `path` relative to `top`, `.` dropped and `name/..` folded by name (as git stores a link's
/// target); `None` when it leaves `top`.
fn top_relative(top: &Path, path: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(top).ok()?;
    let mut parts: Vec<&std::ffi::OsStr> = Vec::new();
    for part in rest.components() {
        match part {
            Component::Normal(name) => parts.push(name),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(parts.iter().collect())
}

/// The blob `oid`'s bytes: from the object store, else after one fetch from the promisor
/// remote (with every other blob [`super::prefetch`] was asked for). `shown` names the file in
/// errors.
pub fn read(top: &Path, oid: &str, shown: &str) -> Result<Vec<u8>> {
    if let Some(bytes) = super::objects::kept(top, oid) {
        return Ok(bytes.to_vec());
    }
    let missing = super::objects::load(top, &std::collections::BTreeSet::from([oid.to_string()]))?;
    if let Some(why) = missing.get(oid) {
        return Err(unreadable(shown, why.clone()));
    }
    if let Some(bytes) = super::objects::kept(top, oid) {
        return Ok(bytes.to_vec());
    }
    // Past what the process keeps: read it on its own.
    let output = crate::git::command(top)
        .args(["cat-file", "blob", oid])
        .output()
        .context("running git cat-file")?;
    if !output.status.success() {
        bail!("git cat-file blob {oid} failed for `{shown}`");
    }
    Ok(output.stdout)
}
