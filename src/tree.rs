//! Reading the project's files the way CI's checkout has them: a file git ignores is never
//! there, a tracked file is, and its content comes from disk. An untracked file git doesn't
//! ignore counts as the disk has it (one about to be committed, or a project before its first
//! commit). Planning asks "which file is
//! there" (a lockfile, a version file, a script a step names) and reads its text; an untracked
//! or ignored file of the same name (a local `Cargo.lock`, a contributor's `.node-version`, build
//! output) must change neither the answer nor the hash, since CI's clean checkout never has it.
//!
//! Every read of a project file in `src/inputs` and `src/modules` goes through here
//! (`tests/tree_reads_only.rs` fails any other). Outside a git repository, or for a path outside
//! its work tree, the disk answers, as before.
//!
//! A tracked file a sparse checkout left off the disk (skip-worktree) is read from git: the index
//! names its blob, and a partial clone fetches a blob it lacks (`blobs`, `fetch`). One that can't
//! be read that way is an [`Unreadable`] error, never "not there": a missing manifest would
//! silently change the derived inputs, and hashing makes the hash a value used once instead.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

mod blobs;
mod fetch;
mod listed;

pub use blobs::{MAX_LINKS, Unreadable, is_unreadable};
pub use fetch::TOKEN_VAR;
pub use listed::Listing;

/// What git tracks at a path, relative to the directory it was asked from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A tracked file (or symlink, or gitlink). `skip_worktree` when git is told it's absent
    /// from the disk on purpose, as a sparse checkout does.
    File { skip_worktree: bool },
    /// Git tracks files under it.
    Dir,
    /// Git tracks nothing at or under it, but there's an untracked file there that git doesn't
    /// ignore (one about to be committed, or a project before its first commit): the disk
    /// answers.
    Untracked,
    /// Git tracks nothing at or under it, and ignores anything the disk has there (a local
    /// `Cargo.lock`, build output): never there, as in CI's checkout.
    Ignored,
    /// Not git's to answer: no repository, or a path outside its work tree. The disk decides.
    Disk,
}

/// What git tracks at `rel` (relative to `base`, or absolute), remembered inside a
/// [`crate::pathspec::Snapshot`]. The repository `base` is in answers, so a nested `.git` it
/// doesn't know about (a stray `git init`, an upstream cloned over a vendored copy) never answers
/// for files it tracks; a submodule's index answers for the files inside it.
pub fn entry(base: &Path, rel: &Path) -> Result<Entry> {
    if let Some((submodule, inside)) = submodule(base, rel)? {
        return entry(&submodule, &inside);
    }
    if crate::pathspec::snapshot_active() {
        return listed::entry(base, rel);
    }
    read_entry(base, rel)
}

/// The submodule `rel` is inside, and its path there: the nearest directory above it that holds
/// a `.git` and that the repository `base` is in tracks as a gitlink (mode 160000). A nested
/// repository it doesn't track as one never takes over. `None` when there's none.
fn submodule(base: &Path, rel: &Path) -> Result<Option<(PathBuf, PathBuf)>> {
    let full = base.join(rel);
    let (Some(parent), Some(name)) = (full.parent(), full.file_name()) else {
        return Ok(None);
    };
    if Path::new(name) == Path::new("..") {
        return Ok(None);
    }
    // tree: the directory a path is in, to find the repository that tracks it
    let Ok(parent) = std::fs::canonicalize(parent) else {
        return Ok(None);
    };
    // tree: the directory git is asked from, to find its repository's top level
    let Ok(dir) = std::fs::canonicalize(base) else {
        return Ok(None);
    };
    let Some(top) = listed::repository_top(&dir)? else {
        return Ok(None);
    };
    for above in parent.ancestors() {
        if above == top.as_path() || !above.starts_with(&top) {
            break;
        }
        // tree: whether a directory holds a repository (a submodule's checkout)
        if !above.join(".git").exists() {
            continue;
        }
        let Some(at) = above.strip_prefix(&top).ok().and_then(Path::to_str) else {
            continue;
        };
        if listed::is_gitlink(&top, at)? {
            let inside = parent
                .strip_prefix(above)
                .unwrap_or(Path::new(""))
                .join(name);
            return Ok(Some((above.to_path_buf(), inside)));
        }
    }
    Ok(None)
}

/// [`entry`] outside a snapshot: one `git ls-files` for the path (and one more for an untracked
/// one), so a question about one file never lists the whole tree.
fn read_entry(base: &Path, rel: &Path) -> Result<Entry> {
    let Some(text) = rel.to_str() else {
        // git can't be asked about a name that isn't UTF-8, and cigen never tracks one.
        return Ok(Entry::Disk);
    };
    let output = crate::git::command(base)
        .args(["ls-files", "-z", "-v", "--"])
        .arg(format!(":(literal){text}"))
        // Untranslated, so "not a git repository" and "outside repository" can be recognised.
        .env("LC_ALL", "C")
        .output()
        .with_context(|| format!("running git ls-files for `{text}`"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("not a git repository") || stderr.contains("outside repository") {
            return Ok(Entry::Disk);
        }
        bail!("git ls-files failed for `{text}`: {}", stderr.trim());
    }
    let prefix = output_name(base, rel);
    let mut entry = Entry::Ignored;
    for line in output.stdout.split(|byte| *byte == 0) {
        let Some((tag, name)) = line
            .split_first()
            .and_then(|(tag, rest)| rest.strip_prefix(b" ").map(|name| (*tag, name)))
        else {
            continue;
        };
        if prefix.as_deref() == Some(name) {
            // `S`, or `s` when it's assume-unchanged too.
            return Ok(Entry::File {
                skip_worktree: tag.eq_ignore_ascii_case(&b'S'),
            });
        }
        entry = Entry::Dir;
    }
    if entry == Entry::Ignored && untracked_unignored(base, text)? {
        entry = Entry::Untracked;
    }
    Ok(entry)
}

/// Whether the disk has an untracked file at or under `text` that git doesn't ignore.
fn untracked_unignored(base: &Path, text: &str) -> Result<bool> {
    let output = crate::git::command(base)
        .args(["ls-files", "-z", "--others", "--exclude-standard", "--"])
        .arg(format!(":(literal){text}"))
        .env("LC_ALL", "C")
        .output()
        .with_context(|| format!("running git ls-files --others for `{text}`"))?;
    if !output.status.success() {
        bail!(
            "git ls-files --others failed for `{text}`: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(!output.stdout.is_empty())
}

/// `rel` as `git ls-files` prints it when run from `base`: relative to `base`, normalised (no
/// `.` parts, `name/..` folded, no trailing `/`; a leading `..` stays, as git prints it). `None`
/// when it can't be compared (an absolute path outside `base`).
pub(crate) fn output_name(base: &Path, rel: &Path) -> Option<Vec<u8>> {
    use std::path::Component;
    let rel = if rel.is_absolute() {
        rel.strip_prefix(base).ok()?
    } else {
        rel
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in rel.components() {
        match part {
            Component::Normal(name) => parts.push(name.to_str()?),
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(&last) if last != ".." => {
                    parts.pop();
                }
                _ => parts.push(".."),
            },
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(parts.join("/").into_bytes())
}

fn full(base: &Path, rel: &Path) -> PathBuf {
    base.join(rel)
}

/// What a tracked path a sparse checkout left off the disk is, read from git (`None` when it's
/// on disk, or not left out).
fn left_out(
    base: &Path,
    rel: &Path,
    skip_worktree: bool,
) -> Result<Option<(PathBuf, blobs::Absent)>> {
    let path = full(base, rel);
    // tree: whether a skip-worktree file is on disk
    if !skip_worktree || path.symlink_metadata().is_ok() {
        return Ok(None);
    }
    if let Some((submodule, inside)) = submodule(base, rel)? {
        return left_out(&submodule, &inside, true);
    }
    // tree: the directory git is asked from, to name the path from the top level
    let dir =
        std::fs::canonicalize(base).with_context(|| format!("resolving `{}`", base.display()))?;
    let top = listed::repository_top(&dir)?
        .with_context(|| format!("`{}` is skip-worktree outside a repository", rel.display()))?;
    Ok(Some((top.clone(), blobs::absent(&top, &dir, rel)?)))
}

/// Whether `rel` is a file CI's checkout has: tracked (or untracked and not ignored), and a file
/// on disk (following a link). An ignored file isn't. Outside git, whether it's a file on disk.
pub fn is_file(base: &Path, rel: &Path) -> Result<bool> {
    let path = full(base, rel);
    match entry(base, rel)? {
        Entry::Disk | Entry::Untracked => Ok(path.is_file()),
        Entry::File { skip_worktree } => match left_out(base, rel, skip_worktree)? {
            None => Ok(path.is_file()),
            Some((_, blobs::Absent::File(_))) => Ok(true),
            Some((_, blobs::Absent::NotFile)) => Ok(false),
            Some((top, blobs::Absent::OnDisk(target))) => is_file(&top, &target),
        },
        // A tracked link to a directory is a directory.
        Entry::Dir | Entry::Ignored => Ok(false),
    }
}

/// Whether `rel` is a directory CI's checkout has: one git tracks files under, or a tracked
/// link to a directory. Outside git, whether it's a directory on disk.
pub fn is_dir(base: &Path, rel: &Path) -> Result<bool> {
    let path = full(base, rel);
    match entry(base, rel)? {
        Entry::Disk | Entry::Untracked => Ok(path.is_dir()),
        Entry::Dir => Ok(true),
        Entry::File { .. } => Ok(path.is_dir()),
        Entry::Ignored => Ok(false),
    }
}

/// [`is_file`] or [`is_dir`].
pub fn exists(base: &Path, rel: &Path) -> Result<bool> {
    Ok(is_file(base, rel)? || is_dir(base, rel)?)
}

/// The text of `rel` when CI's checkout has it as a file, else `None` (ignored, absent, a
/// directory, or deleted). An unreadable file, or one that isn't UTF-8, is an error.
pub fn read_to_string(base: &Path, rel: &Path) -> Result<Option<String>> {
    let Some(bytes) = read(base, rel)? else {
        return Ok(None);
    };
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| anyhow::anyhow!("`{}` isn't UTF-8", rel.display()))
}

/// The text of `rel`, which must be a file CI's checkout has: for a file planning already found,
/// or one whose absence is an error.
pub fn read_file(base: &Path, rel: &Path) -> Result<String> {
    read_to_string(base, rel)?.with_context(|| {
        format!(
            "there's no `{}` (a file git ignores doesn't count: CI's checkout never has it)",
            rel.display()
        )
    })
}

/// [`read_to_string`]'s bytes.
pub fn read(base: &Path, rel: &Path) -> Result<Option<Vec<u8>>> {
    if let Entry::File {
        skip_worktree: true,
    } = entry(base, rel)?
    {
        match left_out(base, rel, true)? {
            None => {}
            Some((top, blobs::Absent::File(oid))) => {
                return blobs::read(&top, &oid, &rel.display().to_string()).map(Some);
            }
            Some((_, blobs::Absent::NotFile)) => return Ok(None),
            Some((top, blobs::Absent::OnDisk(target))) => return read(&top, &target),
        }
    }
    if !is_file(base, rel)? {
        return Ok(None);
    }
    let path = full(base, rel);
    std::fs::read(&path)
        .map(Some)
        .with_context(|| format!("reading `{}`", path.display()))
}

/// Every file under the directory `dir` (relative to `base`), relative to `base` and sorted: in
/// a git repository the tracked ones on disk and the untracked ones it doesn't ignore, else those
/// on disk. A tracked file deleted from disk (not yet staged) is left out, as hashing leaves it
/// out; one a sparse checkout left off the disk (skip-worktree) is listed, and read from git.
pub fn files_under(base: &Path, dir: &Path) -> Result<Vec<PathBuf>> {
    let dir_text = dir.to_string_lossy();
    let output = crate::git::command(base)
        .args([
            "ls-files",
            "-z",
            "-v",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
        ])
        .arg(if dir_text.is_empty() {
            ":(literal).".to_string()
        } else {
            format!(":(literal){dir_text}")
        })
        .env("LC_ALL", "C")
        .output()
        .with_context(|| format!("running git ls-files for `{dir_text}`"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("not a git repository") || stderr.contains("outside repository") {
            return crate::pathspec::files_under(base, dir);
        }
        bail!("git ls-files failed for `{dir_text}`: {}", stderr.trim());
    }
    let mut files = Vec::new();
    // `<tag> <path>`: `?` for an untracked file, `S` (or `s`) for skip-worktree.
    for line in String::from_utf8(output.stdout)
        .context("git ls-files printed a non-UTF-8 path")?
        .split('\0')
    {
        let Some((tag, path)) = line.split_once(' ') else {
            continue;
        };
        let path = PathBuf::from(path);
        // tree: whether a tracked file is still on disk
        if tag != "?" && base.join(&path).symlink_metadata().is_err() {
            // A sparse checkout's file is in CI's checkout, and read from git; one simply
            // deleted isn't.
            if !tag.eq_ignore_ascii_case("S") {
                continue;
            }
        }
        files.push(path);
    }
    files.sort();
    files.dedup();
    Ok(files)
}
