//! [`super::entry`]'s questions to git about one path: the submodule it's in, and what the index
//! (or the untracked files) has there, one `git ls-files` at a time outside a snapshot.

use super::{Entry, listed};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// The submodule `rel` is inside, and its path there: the nearest directory above it that holds
/// a `.git` and that the repository `base` is in tracks as a gitlink (mode 160000). A nested
/// repository it doesn't track as one never takes over. `None` when there's none.
pub(super) fn submodule(base: &Path, rel: &Path) -> Result<Option<(PathBuf, PathBuf)>> {
    let full = base.join(rel);
    let (Some(parent), Some(name)) = (full.parent(), full.file_name()) else {
        return Ok(None);
    };
    if Path::new(name) == Path::new("..") {
        return Ok(None);
    }
    // tree: the directory a path is in, to find the repository that tracks it
    let Ok(parent) = crate::tree::canonical(parent) else {
        return Ok(None);
    };
    // tree: the directory git is asked from, to find its repository's top level
    let Ok(dir) = crate::tree::canonical(base) else {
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
pub(super) fn read_entry(base: &Path, rel: &Path) -> Result<Entry> {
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
