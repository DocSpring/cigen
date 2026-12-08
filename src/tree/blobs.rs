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

fn unreadable(path: &str, why: impl Into<String>) -> anyhow::Error {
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
/// from git and followed through links.
pub fn absent(top: &Path, dir: &Path, rel: &Path) -> Result<Absent> {
    let start = top_relative(top, &dir.join(rel))
        .with_context(|| format!("`{}` isn't inside the repository", rel.display()))?;
    let shown = rel.display().to_string();
    let mut path = start;
    for _ in 0..=MAX_LINKS {
        let full = top.join(&path);
        // tree: whether a link's target is on disk (the start never is)
        if full.symlink_metadata().is_ok() {
            return Ok(Absent::OnDisk(path));
        }
        let Some((mode, oid)) = index_entry(top, &path)? else {
            return Ok(Absent::NotFile);
        };
        match mode.as_str() {
            "100644" | "100755" => return Ok(Absent::File(oid)),
            "120000" => {
                let target = blob(top, &oid, &shown)?;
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

/// The index's mode and object ID for `path` (relative to `top`), or `None` if it's untracked.
fn index_entry(top: &Path, path: &Path) -> Result<Option<(String, String)>> {
    let name = path.to_str().context("a path that isn't UTF-8")?;
    let output = crate::git::command(top)
        .args(["ls-files", "-s", "-z", "--"])
        .arg(format!(":(literal){name}"))
        .env("LC_ALL", "C")
        .output()
        .context("running git ls-files -s")?;
    if !output.status.success() {
        bail!(
            "git ls-files -s failed for `{name}`: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    for record in stdout.split('\0') {
        // `<mode> <oid> <stage>\t<path>`
        let Some((meta, listed)) = record.split_once('\t') else {
            continue;
        };
        if listed != name {
            continue;
        }
        let mut fields = meta.split(' ');
        if let (Some(mode), Some(oid)) = (fields.next(), fields.next()) {
            return Ok(Some((mode.to_string(), oid.to_string())));
        }
    }
    Ok(None)
}

/// The blob `oid`'s bytes: from the object store, else after one fetch from the promisor
/// remote. `shown` names the file in errors.
pub fn read(top: &Path, oid: &str, shown: &str) -> Result<Vec<u8>> {
    blob(top, oid, shown)
}

fn blob(top: &Path, oid: &str, shown: &str) -> Result<Vec<u8>> {
    if let Some(bytes) = cat_file(top, oid)? {
        return Ok(bytes);
    }
    super::fetch::fetch(top, oid).map_err(|why| unreadable(shown, why))?;
    cat_file(top, oid)?.ok_or_else(|| {
        unreadable(
            shown,
            format!("its blob {oid} is still missing after fetching it from the promisor remote"),
        )
    })
}

/// `git cat-file blob <oid>` with lazy fetching off: the bytes, or `None` when the object
/// store doesn't have it.
fn cat_file(top: &Path, oid: &str) -> Result<Option<Vec<u8>>> {
    let output = crate::git::command(top)
        .args(["cat-file", "blob", oid])
        .output()
        .context("running git cat-file")?;
    Ok(output.status.success().then_some(output.stdout))
}
