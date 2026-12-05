//! A copy of a job's workspace and `HOME` as they were when a background step started. The
//! step's work runs in that copy, at its wait, and what it changed merges back into the job's
//! own: so it sees neither what later steps wrote nor what another background step wrote, as
//! on GitHub it can't count on either. A path both it and the job changed is a conflict, and
//! then none of what it changed merges back.

use super::JobContext;
use crate::cache::copy_tree;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The copy, kept under the job's temporary directory until the step's work has run.
pub(super) struct Snapshot {
    dir: PathBuf,
}

/// What a path holds, enough to tell whether it changed.
#[derive(PartialEq, Eq)]
enum Entry {
    Dir,
    File { digest: Vec<u8>, executable: bool },
    Symlink(PathBuf),
}

/// The roots a snapshot copies, with the name a conflict gives each.
fn roots<'a>(ctx: &'a JobContext) -> [(&'static str, &'a Path); 2] {
    [("workspace", &ctx.workspace), ("HOME", &ctx.home)]
}

impl Snapshot {
    /// Copies the job's workspace and `HOME` as they are now. `index` tells copies apart.
    pub(super) fn take(ctx: &JobContext, index: usize) -> Result<Self> {
        let dir = ctx.temp.join(format!("background-{index}"));
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        for (name, root) in roots(ctx) {
            let copy = dir.join(name);
            std::fs::create_dir_all(&copy)?;
            if root.exists() {
                copy_tree(root, &copy, &copy)?;
            }
        }
        Ok(Self { dir })
    }

    /// Runs `work` on the job's workspace and `HOME` as they were when this snapshot was taken,
    /// then merges what it changed into the job's current ones. Returns `work`'s result and the
    /// paths both it and the job changed; with any, the job's files stay as they were.
    pub(super) fn run_in<T>(
        self,
        ctx: &JobContext,
        work: impl FnOnce() -> Result<T>,
    ) -> Result<(T, Vec<String>)> {
        // Each root moves aside, and the copy takes its place: the work sees the paths it
        // would have.
        for (name, root) in roots(ctx) {
            let current = self.dir.join(format!("current-{name}"));
            std::fs::rename(root, &current)
                .with_context(|| format!("moving {} aside", root.display()))?;
            copy_tree(&self.dir.join(name), root, root)?;
        }
        let result = work();
        // First every conflict, in both roots; then, only with none, what the work changed.
        let mut conflicts = Vec::new();
        let mut merges = Vec::new();
        for (name, root) in roots(ctx) {
            let base = self.dir.join(name);
            let current = self.dir.join(format!("current-{name}"));
            let before = entries(&base)?;
            let (after, now) = (entries(root)?, entries(&current)?);
            let theirs = changes(&before, &after);
            let ours = changes(&before, &now);
            let mut apply_here = Vec::new();
            for (path, entry) in &theirs {
                let clash = match ours.get(path) {
                    Some(other) => other != entry,
                    // A directory one side removed (or replaced with a file) while the other
                    // changed something in it.
                    None => {
                        removes_above(&ours, path)
                            || (!matches!(entry, Some(Entry::Dir)) && changed_below(&ours, path))
                    }
                };
                if clash {
                    conflicts.push(format!("{name}/{path}"));
                } else if !ours.contains_key(path) {
                    apply_here.push((path.clone(), entry.is_some()));
                }
            }
            merges.push((root, current, apply_here));
        }
        for (root, current, apply_here) in merges {
            if conflicts.is_empty() {
                for (path, present) in apply_here {
                    apply(root, &current, &path, present)?;
                }
            }
            std::fs::remove_dir_all(root)?;
            std::fs::rename(&current, root)?;
        }
        std::fs::remove_dir_all(&self.dir)?;
        Ok((result?, conflicts))
    }

    /// Drops the copy: the step's work never runs.
    pub(super) fn discard(self) -> Result<()> {
        std::fs::remove_dir_all(&self.dir)?;
        Ok(())
    }
}

/// Every path under `root`, relative to it, with what it holds.
fn entries(root: &Path) -> Result<BTreeMap<String, Entry>> {
    let mut entries = BTreeMap::new();
    for entry in walkdir::WalkDir::new(root).min_depth(1) {
        let entry = entry?;
        let path = entry
            .path()
            .strip_prefix(root)?
            .to_string_lossy()
            .into_owned();
        let kind = entry.file_type();
        let value = if kind.is_symlink() {
            Entry::Symlink(std::fs::read_link(entry.path())?)
        } else if kind.is_dir() {
            Entry::Dir
        } else {
            Entry::File {
                digest: Sha256::digest(std::fs::read(entry.path())?).to_vec(),
                executable: executable(&entry.metadata()?),
            }
        };
        entries.insert(path, value);
    }
    Ok(entries)
}

#[cfg(unix)]
fn executable(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_: &std::fs::Metadata) -> bool {
    false
}

/// The paths that differ between `before` and `after`: what each holds after, or `None` when
/// it's gone.
fn changes<'a>(
    before: &BTreeMap<String, Entry>,
    after: &'a BTreeMap<String, Entry>,
) -> BTreeMap<String, Option<&'a Entry>> {
    let mut changed = BTreeMap::new();
    for (path, entry) in after {
        if before.get(path) != Some(entry) {
            changed.insert(path.clone(), Some(entry));
        }
    }
    for path in before.keys() {
        if !after.contains_key(path) {
            changed.insert(path.clone(), None);
        }
    }
    changed
}

/// Whether `changes` removes, or replaces with something other than a directory, a directory
/// above `path`.
fn removes_above(changes: &BTreeMap<String, Option<&Entry>>, path: &str) -> bool {
    path.match_indices('/').any(|(end, _)| {
        changes
            .get(&path[..end])
            .is_some_and(|entry| !matches!(entry, Some(Entry::Dir)))
    })
}

/// Whether `changes` changes anything below `path`.
fn changed_below(changes: &BTreeMap<String, Option<&Entry>>, path: &str) -> bool {
    let prefix = format!("{path}/");
    changes
        .range(prefix.clone()..)
        .next()
        .is_some_and(|(key, _)| key.starts_with(&prefix))
}

/// Makes `path` under `into` what it is under `from`: copied when it's there, removed when it
/// isn't. Paths come in order, so a directory comes before what it holds.
fn apply(from: &Path, into: &Path, path: &str, present: bool) -> Result<()> {
    let target = into.join(path);
    let existing = target.symlink_metadata().ok();
    if let Some(metadata) = &existing
        && (metadata.is_dir() != from.join(path).is_dir() || !present)
    {
        if metadata.is_dir() {
            std::fs::remove_dir_all(&target)?;
        } else {
            std::fs::remove_file(&target)?;
        }
    }
    if !present {
        return Ok(());
    }
    let source = from.join(path);
    if source.symlink_metadata()?.is_dir() {
        std::fs::create_dir_all(&target)?;
    } else {
        copy_tree(&source, &target, into)?;
    }
    Ok(())
}
