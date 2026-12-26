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
    /// Untracked files git doesn't ignore, each listed (never a directory standing for its
    /// files, which `--directory` would print even when git ignores every file in it); a nested
    /// repository the index doesn't track ends in `/`, and stands only for itself.
    untracked: BTreeSet<String>,
    /// Tracked gitlinks (mode 160000): submodules, whose own index answers inside them.
    gitlinks: BTreeSet<String>,
    /// Tracked files git records as executable (mode 100755).
    executable: BTreeSet<String>,
}

pub(super) fn entry(dir: &Path, rel: &Path) -> Result<Entry> {
    let Some(top) = repository_top(dir)? else {
        return Ok(Entry::Disk);
    };
    let Some(path) = top_path(&top, dir, rel) else {
        return Ok(Entry::Disk);
    };
    let listing = crate::pathspec::snapshot_listing(&top, || read(&top))?;
    Ok(listing.entry(&path))
}

/// Whether git records the tracked file `rel` (from `dir`) as executable, as CI's checkout
/// makes it. `None` when git doesn't track it as a file there: no repository, outside its work
/// tree, untracked, or not a plain file.
pub(super) fn executable(dir: &Path, rel: &Path) -> Result<Option<bool>> {
    let Some(top) = repository_top(dir)? else {
        return Ok(None);
    };
    let Some(path) = top_path(&top, dir, rel) else {
        return Ok(None);
    };
    let listing = crate::pathspec::snapshot_listing(&top, || read(&top))?;
    Ok((listing.tracked.contains_key(&path)).then(|| listing.executable.contains(&path)))
}

/// The files in the listing of the repository `dir` is in, under `dir`, whose path from `dir`
/// `keep` accepts, as paths from `dir`: tracked, or untracked and not ignored. None outside a
/// git repository. No git command runs inside a snapshot, and no directory is listed, so a
/// file name git can't print as UTF-8 elsewhere in the tree doesn't matter.
pub fn files_matching(dir: &Path, keep: impl Fn(&str) -> bool) -> Result<Option<Vec<String>>> {
    let Some(top) = repository_top(dir)? else {
        return Ok(None);
    };
    let Some(base) = crate::tree::canonical(dir)
        .ok()
        .and_then(|dir| normalised(dir.strip_prefix(&top).ok()?))
    else {
        return Ok(None);
    };
    let listing = crate::pathspec::snapshot_listing(&top, || read(&top))?;
    let prefix = if base.is_empty() {
        String::new()
    } else {
        format!("{base}/")
    };
    let found = (listing.tracked.keys())
        .chain(listing.untracked.iter().filter(|path| !path.ends_with('/')))
        .filter_map(|path| path.strip_prefix(&prefix))
        .filter(|path| keep(path))
        .map(str::to_string)
        .collect::<BTreeSet<_>>();
    Ok(Some(found.into_iter().collect()))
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
        // As `ls-files --others -- <path>` answers: the file itself, or a directory with an
        // unignored untracked file (or nested repository) under it.
        let untracked = self.untracked.contains(path)
            || self
                .untracked
                .range(under.clone()..)
                .next()
                .is_some_and(|name| name.starts_with(&under));
        if untracked {
            Entry::Untracked
        } else {
            Entry::Ignored
        }
    }
}

/// `rel` (relative to `dir`, or absolute) as a path from the top level `top`: its directory
/// resolved as git resolves the directory it runs in, `.` dropped and `name/..` folded. `None`
/// when it's outside `top` or isn't UTF-8.
fn top_path(top: &Path, dir: &Path, rel: &Path) -> Option<String> {
    let full = dir.join(rel);
    let resolved = match (full.parent(), full.file_name()) {
        (Some(parent), Some(name)) if Path::new(name) != Path::new("..") => {
            // tree: the directory a path is in, to name it from the top level
            crate::tree::canonical(parent)
                .ok()
                .map(|parent| parent.join(name))
        }
        _ => None,
    };
    let full = match resolved {
        Some(full) => full,
        // tree: the directory git is asked from, when the path's own isn't on disk
        None => crate::tree::canonical(dir).ok()?.join(rel),
    };
    normalised(full.strip_prefix(top).ok()?)
}

/// Whether the repository at `top` tracks `at` (a path from the top level) as a gitlink.
pub(super) fn is_gitlink(top: &Path, at: &str) -> Result<bool> {
    if crate::pathspec::snapshot_active() {
        let listing = crate::pathspec::snapshot_listing(top, || read(top))?;
        return Ok(listing.gitlinks.contains(at));
    }
    Ok(ls_files(top, &["-s", "--", &format!(":(literal){at}")])?
        .iter()
        .any(|line| {
            let line = String::from_utf8_lossy(line);
            line.starts_with("160000 ") && line.split_once('\t').is_some_and(|(_, name)| name == at)
        }))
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

/// The top level of the repository `dir` is in, resolved (remembered inside a snapshot), or
/// `None` outside one.
pub fn repository_top(dir: &Path) -> Result<Option<PathBuf>> {
    crate::pathspec::snapshot_top(dir, || top_level(dir))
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
    let top = crate::tree::canonical(Path::new(top.trim()))
        .context("resolving the repository's top level")?;
    Ok(Some(top))
}

fn read(top: &Path) -> Result<Listing> {
    let mut listing = Listing::default();
    // `<tag> <mode> <oid> <stage>\t<path>`
    for line in ls_files(top, &["-v", "-s"])? {
        let line = String::from_utf8_lossy(&line);
        let (Some(tag), Some((meta, name))) = (line.bytes().next(), line.split_once('\t')) else {
            continue;
        };
        // `S`, or `s` when it's assume-unchanged too.
        let tag = if tag.eq_ignore_ascii_case(&b'S') {
            b'S'
        } else {
            tag
        };
        match meta.split(' ').nth(1) {
            Some("160000") => {
                listing.gitlinks.insert(name.to_string());
            }
            Some("100755") => {
                listing.executable.insert(name.to_string());
            }
            _ => {}
        }
        listing.tracked.insert(name.to_string(), tag);
    }
    for line in ls_files(top, &["--others", "--exclude-standard"])? {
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
