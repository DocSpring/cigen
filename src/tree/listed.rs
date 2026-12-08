//! [`super::entry`] inside a snapshot: each repository's listing is read once (what it tracks,
//! and the untracked files it doesn't ignore), and every question about it is answered from
//! that, so hashing every instance of a matrix job reads git no more than hashing one (#360).

use super::Entry;
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

/// What one repository lists, by path relative to its top level.
#[derive(Debug, Default)]
pub struct Listing {
    /// Each tracked path and its `ls-files -v` tag (`S` for skip-worktree).
    tracked: BTreeMap<String, u8>,
    /// Untracked paths git doesn't ignore; a directory with nothing tracked ends in `/`.
    untracked: BTreeSet<String>,
}

pub(super) fn entry(dir: &Path, rel: &Path) -> Result<Entry> {
    let Some(top) = crate::pathspec::snapshot_top(dir, || top_level(dir))? else {
        return Ok(Entry::Disk);
    };
    // tree: the directory git is asked from, to name the path from the top level
    let Ok(dir) = std::fs::canonicalize(dir) else {
        return Ok(Entry::Disk);
    };
    let Ok(inside) = dir.strip_prefix(&top) else {
        return Ok(Entry::Disk);
    };
    let Some(path) = normalised(&inside.join(rel)) else {
        return Ok(Entry::Disk);
    };
    let listing = crate::pathspec::snapshot_listing(&top, || read(&top))?;
    Ok(listing.entry(&path))
}

impl Listing {
    fn entry(&self, path: &str) -> Entry {
        if path.is_empty() {
            return if self.tracked.is_empty() {
                Entry::Untracked
            } else {
                Entry::Dir
            };
        }
        if let Some(tag) = self.tracked.get(path) {
            return Entry::File {
                skip_worktree: *tag == b'S',
            };
        }
        let under = format!("{path}/");
        if self
            .tracked
            .range(under.clone()..)
            .next()
            .is_some_and(|(name, _)| name.starts_with(&under))
        {
            return Entry::Dir;
        }
        let untracked = self.untracked.contains(path)
            || self.untracked.contains(&under)
            || self
                .untracked
                .range(under.clone()..)
                .next()
                .is_some_and(|name| name.starts_with(&under))
            || self
                .untracked
                .iter()
                .any(|name| name.ends_with('/') && path.starts_with(name.as_str()));
        if untracked {
            Entry::Untracked
        } else {
            Entry::Ignored
        }
    }
}

/// `path` relative to the top level, `.` parts dropped and `name/..` folded; `None` when it
/// leaves the top level or isn't UTF-8.
fn normalised(path: &Path) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => parts.push(name.to_str()?),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(parts.join("/"))
}

/// The top level of the repository `dir` is in, resolved, or `None` outside one.
fn top_level(dir: &Path) -> Result<Option<PathBuf>> {
    let output = crate::git::command(dir)
        .args(["rev-parse", "--show-toplevel"])
        .env("LC_ALL", "C")
        .output()
        .context("running git rev-parse --show-toplevel")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("not a git repository") {
            return Ok(None);
        }
        bail!("git rev-parse --show-toplevel failed: {}", stderr.trim());
    }
    let top = String::from_utf8(output.stdout).context("git printed a non-UTF-8 top level")?;
    // tree: the repository's own top level
    let top = std::fs::canonicalize(top.trim()).context("resolving the repository's top level")?;
    Ok(Some(top))
}

fn read(top: &Path) -> Result<Listing> {
    let mut listing = Listing::default();
    for line in ls_files(top, &["-v"])? {
        if let Some((tag, name)) = line.split_first().and_then(|(tag, rest)| {
            rest.strip_prefix(b" ")
                .map(|name| (*tag, String::from_utf8_lossy(name).into_owned()))
        }) {
            listing.tracked.insert(name, tag);
        }
    }
    for line in ls_files(top, &["--others", "--exclude-standard", "--directory"])? {
        listing
            .untracked
            .insert(String::from_utf8_lossy(&line).into_owned());
    }
    Ok(listing)
}

fn ls_files(top: &Path, args: &[&str]) -> Result<Vec<Vec<u8>>> {
    let output = crate::git::command(top)
        .args(["ls-files", "-z"])
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .context("running git ls-files")?;
    if !output.status.success() {
        bail!(
            "git ls-files {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(<[u8]>::to_vec)
        .collect())
}
