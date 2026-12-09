//! Reading a path as CI's checkout has it: from disk, or from git when a sparse checkout left
//! it out (skip-worktree), or when it's a tracked link on disk whose target the checkout left
//! out.

use super::{Entry, blobs, entry, index, listed, objects, submodule};
use anyhow::{Context, Result};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn full(base: &Path, rel: &Path) -> PathBuf {
    base.join(rel)
}

/// What a tracked path is when git, not the disk, has to answer: it's off the disk
/// (skip-worktree), or a link on disk that doesn't resolve there. `None` when the disk answers.
fn left_out(
    base: &Path,
    rel: &Path,
    skip_worktree: bool,
) -> Result<Option<(PathBuf, blobs::Absent)>> {
    let path = full(base, rel);
    // tree: whether the path is on disk, and a link that resolves there
    let from_link = match path.symlink_metadata() {
        Ok(metadata) => {
            // tree: whether a link on disk resolves
            if !metadata.file_type().is_symlink() || path.metadata().is_ok() {
                return Ok(None);
            }
            true
        }
        Err(_) if !skip_worktree => return Ok(None),
        Err(_) => false,
    };
    if let Some((submodule, inside)) = submodule(base, rel)? {
        return left_out(&submodule, &inside, skip_worktree);
    }
    // tree: the directory git is asked from, to name the path from the top level
    let dir =
        std::fs::canonicalize(base).with_context(|| format!("resolving `{}`", base.display()))?;
    let top = listed::repository_top(&dir)?
        .with_context(|| format!("`{}` is tracked outside a repository", rel.display()))?;
    Ok(Some((
        top.clone(),
        blobs::absent(&top, &dir, rel, from_link)?,
    )))
}

/// Whether `rel` is a file CI's checkout has: tracked (or untracked and not ignored), and a file
/// on disk (following a link). An ignored file isn't. Outside git, whether it's a file on disk.
pub fn is_file(base: &Path, rel: &Path) -> Result<bool> {
    let path = full(base, rel);
    match super::entry(base, rel)? {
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
    match super::entry(base, rel)? {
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
    if let Entry::File { skip_worktree } = super::entry(base, rel)? {
        match left_out(base, rel, skip_worktree)? {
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

/// [`read`], or `None` for a file larger than `limit` bytes: a file on disk by its size, without
/// reading it; one read from git once it's read.
pub fn read_at_most(base: &Path, rel: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    // tree: the size of a file on disk, so a large one isn't read
    if let Ok(metadata) = full(base, rel).metadata()
        && metadata.is_file()
        && metadata.len() > limit
    {
        return Ok(None);
    }
    Ok(read(base, rel)?.filter(|bytes| bytes.len() as u64 <= limit))
}

/// Gets ready to read `rels` (relative to `base`): every blob a sparse checkout left out among
/// them, read in one `git cat-file --batch`, and the ones a partial clone lacks fetched in one
/// fetch. A read of each afterwards runs no git. Nothing to do outside git, or with nothing left
/// out; a blob the fetch can't get fails only the read that needs it.
pub fn prefetch(base: &Path, rels: &[PathBuf]) -> Result<()> {
    load_left_out(
        base,
        rels,
        |record| record.mode.starts_with("100") || record.mode == "120000",
        false,
    )
}

/// Gets ready to hash `rels` (relative to `base`) in a sparse checkout: the blobs of the links it
/// left out among them, whose text hashing reads, and of every `.gitattributes` it left out,
/// which object hashing reads, in one fetch. A file's own blob isn't needed: it hashes by its
/// object ID. Without this each left-out link fetched its own blob (seven fetches for Vite's
/// lint job). A blob the fetch can't get fails only the read that needs it.
pub fn prefetch_links(base: &Path, rels: &[PathBuf]) -> Result<()> {
    load_left_out(base, rels, |record| record.mode == "120000", true)
}

/// Loads the blobs of the entries among `rels` a sparse checkout left out that `wanted` keeps,
/// with every left-out `.gitattributes` when `attributes`, in one `cat-file --batch` and at
/// most one fetch.
fn load_left_out(
    base: &Path,
    rels: &[PathBuf],
    wanted: impl Fn(&index::Record) -> bool,
    attributes: bool,
) -> Result<()> {
    // tree: the directory git is asked from, to name the paths from the top level
    let Ok(dir) = std::fs::canonicalize(base) else {
        return Ok(());
    };
    let Some(top) = listed::repository_top(&dir)? else {
        return Ok(());
    };
    let records = index::records(&top)?;
    // tree: whether a skip-worktree file is on disk
    let left_out = |name: &str, record: &index::Record| {
        record.skip_worktree && top.join(name).symlink_metadata().is_err()
    };
    let mut oids = BTreeSet::new();
    for rel in rels {
        let Some(name) =
            entry::output_name(&top, &dir.join(rel)).and_then(|name| String::from_utf8(name).ok())
        else {
            continue;
        };
        let Some(record) = records.get(&name) else {
            continue;
        };
        if wanted(record) && left_out(&name, record) {
            oids.insert(record.oid.clone());
        }
    }
    if attributes && !oids.is_empty() {
        for (name, record) in records.iter() {
            let is_attributes = name == ".gitattributes" || name.ends_with("/.gitattributes");
            if is_attributes && left_out(name, record) {
                oids.insert(record.oid.clone());
            }
        }
    }
    if !oids.is_empty() {
        objects::load(&top, &oids)?;
    }
    Ok(())
}

/// Makes sure the object store has every blob in `oids` (in the repository at `top`), fetching
/// the missing ones in one fetch: an [`super::Unreadable`] error naming `what` when one can't be
/// had.
pub fn need_blobs(top: &Path, oids: &BTreeSet<String>, what: &str) -> Result<()> {
    let missing = objects::load(top, oids)?;
    if let Some((oid, why)) = missing.into_iter().next() {
        return Err(blobs::unreadable(what, format!("blob {oid}: {why}")));
    }
    Ok(())
}

/// Whether `rel` is a link in CI's checkout: one on disk, or a tracked link (mode 120000) a
/// sparse checkout left off the disk.
pub fn is_link(base: &Path, rel: &Path) -> Result<bool> {
    let path = full(base, rel);
    // tree: whether the path is a link on disk
    if let Ok(metadata) = path.symlink_metadata() {
        return Ok(metadata.file_type().is_symlink());
    }
    Ok(left_out_link(base, rel)?.is_some())
}

/// A link's text (where it points) in CI's checkout: `read_link`'s for one on disk, its blob's
/// for a tracked link a sparse checkout left off the disk. `None` when `rel` is neither. A
/// left-out link git can't give (its blob can't be fetched, it has a merge conflict, its text
/// isn't UTF-8) is an [`super::Unreadable`] error.
pub fn link_text(base: &Path, rel: &Path) -> Result<Option<PathBuf>> {
    let path = full(base, rel);
    // tree: a link's text on disk
    if let Ok(metadata) = path.symlink_metadata() {
        if !metadata.file_type().is_symlink() {
            return Ok(None);
        }
        // tree: a link's text on disk
        let text = std::fs::read_link(&path)
            .with_context(|| format!("reading the link `{}`", path.display()))?;
        return Ok(Some(text));
    }
    let Some((top, record)) = left_out_link(base, rel)? else {
        return Ok(None);
    };
    let shown = rel.display().to_string();
    if record.conflicted {
        return Err(blobs::unreadable(
            &shown,
            "it has a merge conflict, so no one version of it is the commit's",
        ));
    }
    let text = blobs::read(&top, &record.oid, &shown)?;
    let text = String::from_utf8(text)
        .map_err(|_| blobs::unreadable(&shown, "it's a link whose target isn't UTF-8"))?;
    Ok(Some(PathBuf::from(text)))
}

/// The top level and index record of `rel`, when it's a tracked link (mode 120000) a sparse
/// checkout left off the disk.
fn left_out_link(base: &Path, rel: &Path) -> Result<Option<(PathBuf, index::Record)>> {
    let Entry::File {
        skip_worktree: true,
    } = super::entry(base, rel)?
    else {
        return Ok(None);
    };
    // tree: the directory git is asked from, to name the path from the top level
    let Ok(dir) = std::fs::canonicalize(base) else {
        return Ok(None);
    };
    let Some(top) = listed::repository_top(&dir)? else {
        return Ok(None);
    };
    let Some(name) =
        entry::output_name(&top, &dir.join(rel)).and_then(|name| String::from_utf8(name).ok())
    else {
        return Ok(None);
    };
    let record = index::records(&top)?
        .get(&name)
        .filter(|record| record.mode == "120000")
        .cloned();
    Ok(record.map(|record| (top, record)))
}

/// Whether a sparse checkout left a `.gitattributes` off the disk in the repository `base` is
/// in, after making sure the object store has every one it left out: git reads a left-out one
/// from the index, but with lazy fetching off (`crate::git::NO_LAZY_FETCH`) a blob a partial
/// clone lacks would silently give no attributes, and an eol change wouldn't move the hash. One
/// that can't be fetched is an [`super::Unreadable`] error.
pub fn left_out_attributes(base: &Path) -> Result<bool> {
    // tree: the directory git is asked from, to find its repository
    let Ok(dir) = std::fs::canonicalize(base) else {
        return Ok(false);
    };
    let Some(top) = listed::repository_top(&dir)? else {
        return Ok(false);
    };
    let records = index::records(&top)?;
    let oids: BTreeSet<String> = records
        .iter()
        .filter(|(name, record)| {
            let attributes = *name == ".gitattributes" || name.ends_with("/.gitattributes");
            // tree: whether a skip-worktree file is on disk
            attributes && record.skip_worktree && top.join(name).symlink_metadata().is_err()
        })
        .map(|(_, record)| record.oid.clone())
        .collect();
    if oids.is_empty() {
        return Ok(false);
    }
    need_blobs(&top, &oids, ".gitattributes")?;
    Ok(true)
}
