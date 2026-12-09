//! Hashing a tracked symlink. git tracks a link's text (where it points), not what it points at,
//! but a job reads what it points at, so a link's digest covers:
//!
//! - its text, as `read_link` gives it, so re-pointing a link changes the hash;
//! - where it resolves, as a path in the repository, so re-pointing a link in a chain changes it
//!   even when the new target has the same content;
//! - what it resolves to: a file's content, or for a directory every tracked file it reaches,
//!   following links inside it (each directory once, so link loops end);
//! - for a link that leaves the repository or doesn't resolve (dangling, or a loop of links), a
//!   marker for which. Its target can't be hashed, so only its text counts;
//! - for a link into a submodule, the commit the submodule is pinned to, checked out or not:
//!   nothing inside a submodule is tracked, and replay's worktrees don't check it out.
//!
//! "Inside" means inside the repository (git's top level; the project directory outside git),
//! not inside the project: a project below the repository root can link to a sibling directory,
//! and a change there must rerun its jobs.
//!
//! Every digest depends only on the files, never on what was hashed before it, and each file
//! and directory is read once per process, so hashing stays linear in the files links reach.
use super::files::{FileHasher, content_digest};
use crate::pathspec::slash;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod lexical;
mod reached;
use lexical::{read_link, walk};

/// Where `absolute` leads, as the kernel would follow it in CI's full checkout: each link on the
/// way expanded, read from disk or, inside the repository at `root`, from git when a sparse
/// checkout left it out, and `..` taken from where the walk is. `None` past 40 links (a loop).
/// For a path a sparse checkout may have left out, where `canonicalize` fails.
pub(crate) fn resolve_path(root: &Path, absolute: &Path) -> Result<Option<PathBuf>> {
    Ok(walk(root, absolute)?.map(|(walked, _)| walked))
}

/// What hashing links has learned about the repository, kept for the whole process.
#[derive(Default)]
pub(super) struct Links {
    /// The repository root (canonical), and every tracked file in it, relative to it and sorted.
    repo: Option<Repo>,
    /// The digest of everything a directory reaches, by its path in the repository.
    reached: BTreeMap<PathBuf, Vec<u8>>,
    /// File content digests, by absolute path.
    content: BTreeMap<PathBuf, Vec<u8>>,
}

struct Repo {
    root: PathBuf,
    files: Vec<PathBuf>,
    /// Each submodule, relative to the root, with the commit it's pinned to.
    pins: BTreeMap<PathBuf, String>,
}

/// What a link resolves to.
enum Target {
    File(PathBuf),
    Directory(PathBuf),
    /// A path in the submodule there, relative to the repository.
    Submodule(PathBuf),
    Outside,
    Unresolved,
}

impl FileHasher {
    /// The digest of the link at `absolute`, in the project at `base`.
    pub(super) fn hash_link(&mut self, base: &Path, absolute: &Path) -> Result<Vec<u8>> {
        let (mut hasher, target) = self.link_digest(base, absolute)?;
        if let Target::Directory(dir) = target {
            let reached = self.reached(&dir)?;
            hasher.update(b"reaches\0");
            hasher.update(&reached);
        }
        Ok(hasher.finalize().to_vec())
    }

    /// A link's digest without what a directory target reaches: its text, where it resolves,
    /// and a file target's content. With where it resolves, for the caller to follow.
    fn link_digest(&mut self, base: &Path, absolute: &Path) -> Result<(Sha256, Target)> {
        // Its text from disk, or from git when a sparse checkout left it out: a left-out link git
        // can't give is an `Unreadable` error, which makes the hash a value used once.
        let root = self.repo(base)?.root.clone();
        let text = read_link(&root, absolute)?
            .map(|text| link_text(&text))
            .unwrap_or_default();
        let mut hasher = Sha256::new();
        // A prefix no regular file's digest input can share with a link's.
        hasher.update(b"cigen-symlink\0");
        hasher.update(text.as_bytes());
        hasher.update([0u8]);
        let (target, through) = self.resolve(base, absolute)?;
        match &target {
            Target::File(path) => {
                hasher.update(b"file\0");
                hasher.update(slash(path).as_bytes());
                hasher.update([0u8]);
                hasher.update(self.content(&root.join(path))?);
            }
            Target::Directory(path) => {
                hasher.update(b"directory\0");
                hasher.update(slash(path).as_bytes());
                hasher.update([0u8]);
            }
            Target::Submodule(path) => {
                let pin = &self.links.repo.as_ref().expect("resolve() loaded it").pins[path];
                hasher.update(b"submodule\0");
                hasher.update(slash(path).as_bytes());
                hasher.update([0u8]);
                hasher.update(pin.as_bytes());
            }
            Target::Outside => hasher.update(b"outside\0"),
            Target::Unresolved => hasher.update(b"unresolved\0"),
        }
        // A submodule the link's path goes through (`vendor/lib/src/../../../a`) counts by its
        // pin, checked out or not: a new pin can change where the link leads.
        let repo = self.repo(base)?;
        let through: BTreeSet<PathBuf> = through
            .iter()
            .filter_map(|path| submodule_holding(repo, path.strip_prefix(&repo.root).ok()?))
            .collect();
        for path in through {
            hasher.update(b"through\0");
            hasher.update(slash(&path).as_bytes());
            hasher.update([0u8]);
            hasher.update(repo.pins[&path].as_bytes());
        }
        Ok((hasher, target))
    }

    /// Where the link at `absolute` resolves, and every path its walk went through. The walk
    /// reads a left-out link from git, so it fails `Unreadable` when git can't give one.
    fn resolve(&mut self, base: &Path, absolute: &Path) -> Result<(Target, Vec<PathBuf>)> {
        let root = self.repo(base)?.root.clone();
        let walked = walk(&root, absolute)?;
        let through = walked
            .as_ref()
            .map(|(_, through)| through.clone())
            .unwrap_or_default();
        let target = match std::fs::canonicalize(absolute) {
            Ok(resolved) => self.on_disk(base, &resolved)?,
            // A link through a submodule that isn't checked out, or through what a sparse
            // checkout left out, doesn't resolve on disk, but its walk names where it goes: a
            // path that exists (out again with `..`), a path inside the submodule, which names
            // the submodule, or a path git tracks.
            Err(_) => match walked {
                None => Target::Unresolved,
                Some((lexical, _)) => match std::fs::canonicalize(&lexical) {
                    Ok(resolved) => self.on_disk(base, &resolved)?,
                    Err(_) => self.off_disk(base, &lexical)?,
                },
            },
        };
        Ok((target, through))
    }

    /// What a resolved path on disk is.
    fn on_disk(&mut self, base: &Path, resolved: &Path) -> Result<Target> {
        let repo = self.repo(base)?;
        let Ok(inside) = resolved.strip_prefix(&repo.root) else {
            return Ok(Target::Outside);
        };
        let inside = inside.to_path_buf();
        if let Some(submodule) = submodule_holding(repo, &inside) {
            return Ok(Target::Submodule(submodule));
        }
        Ok(if resolved.is_dir() {
            Target::Directory(inside)
        } else {
            Target::File(inside)
        })
    }

    /// What a walked path that isn't on disk is: in a submodule, or a file or directory a sparse
    /// checkout left off the disk (read from git, as a full checkout's would be from disk).
    fn off_disk(&mut self, base: &Path, lexical: &Path) -> Result<Target> {
        let repo = self.repo(base)?;
        let root = repo.root.clone();
        let Ok(inside) = lexical.strip_prefix(&root) else {
            return Ok(Target::Unresolved);
        };
        if let Some(submodule) = submodule_holding(repo, inside) {
            return Ok(Target::Submodule(submodule));
        }
        let inside = inside.to_path_buf();
        if crate::tree::is_file(&root, &inside)? {
            return Ok(Target::File(inside));
        }
        if crate::tree::is_dir(&root, &inside)? {
            return Ok(Target::Directory(inside));
        }
        Ok(Target::Unresolved)
    }

    /// What a link's target file digests to. Inside a git repository, as a job's input file
    /// would: its blob ID, mode and the attributes that decide its checkout bytes
    /// (`files/objects.rs`), the same whether it's on disk or a sparse checkout left it out, so
    /// an eol or filter change moves the hash either way. Outside git, its bytes.
    fn content(&mut self, absolute: &Path) -> Result<Vec<u8>> {
        if let Some(digest) = self.links.content.get(absolute) {
            return Ok(digest.clone());
        }
        let root = self.links.repo.as_ref().map(|repo| repo.root.clone());
        let inside = root.as_ref().and_then(|root| {
            Some((
                root.clone(),
                absolute.strip_prefix(root).ok()?.to_path_buf(),
            ))
        });
        let by_object = match &inside {
            Some((root, inside)) => self
                .object_digests(root, std::slice::from_ref(inside), false)?
                .into_iter()
                .next()
                .map(|(_, digest)| digest),
            None => None,
        };
        let digest = match by_object {
            Some(digest) => digest,
            // Outside git, or not a file git hashes (untracked and off the disk is gone).
            None => {
                if absolute.symlink_metadata().is_err()
                    && let Some((_, inside)) = &inside
                {
                    anyhow::bail!("`{}` is neither on disk nor in git", inside.display());
                }
                content_digest(absolute)?
            }
        };
        self.links
            .content
            .insert(absolute.to_path_buf(), digest.clone());
        Ok(digest)
    }

    /// The repository `base` is in, loaded once: its root and its tracked files.
    fn repo(&mut self, base: &Path) -> Result<&Repo> {
        if self.links.repo.is_none() {
            self.links.repo = Some(load_repo(base)?);
        }
        Ok(self.links.repo.as_ref().expect("just loaded"))
    }
}

/// git's top level and its tracked files, or outside git, `base` and the files on disk (links
/// listed as files and never followed, as git lists them).
fn load_repo(base: &Path) -> Result<Repo> {
    let output = crate::git::command(base)
        .args(["rev-parse", "--show-toplevel"])
        .env("LC_ALL", "C")
        .output()
        .context("running git rev-parse --show-toplevel")?;
    if output.status.success() {
        let top = String::from_utf8(output.stdout).context("git printed a non-UTF-8 path")?;
        let root = std::fs::canonicalize(top.trim())
            .with_context(|| format!("resolving the repository root {}", top.trim()))?;
        let files = crate::pathspec::files_under(&root, Path::new(""))?;
        let pins = crate::pathspec::submodule_pins(&root)?;
        return Ok(Repo { root, files, pins });
    }
    let root = std::fs::canonicalize(base)
        .with_context(|| format!("resolving the project directory {}", base.display()))?;
    let files = crate::pathspec::files_under(&root, Path::new(""))?;
    Ok(Repo {
        root,
        files,
        pins: BTreeMap::new(),
    })
}

/// The submodule `inside` (relative to the repository) is in, or is.
fn submodule_holding(repo: &Repo, inside: &Path) -> Option<PathBuf> {
    inside
        .ancestors()
        .find(|path| repo.pins.contains_key(*path))
        .map(Path::to_path_buf)
}

/// A link's text as git records it. On Windows a link's target comes back with `\`, which git
/// stores as `/`; elsewhere a `\` is part of a name.
fn link_text(text: &Path) -> String {
    let text = text.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}
