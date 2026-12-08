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
use super::files::{FileHasher, content_digest, submodule_digest};
use crate::pathspec::slash;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod lexical;
use lexical::{lexical_target, walk};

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
        let mut hasher = self.link_digest(base, absolute)?;
        if let Target::Directory(dir) = self.target(base, absolute)? {
            let reached = self.reached(&dir)?;
            hasher.update(b"reaches\0");
            hasher.update(&reached);
        }
        Ok(hasher.finalize().to_vec())
    }

    /// A link's digest without what a directory target reaches: its text, where it resolves,
    /// and a file target's content.
    fn link_digest(&mut self, base: &Path, absolute: &Path) -> Result<Sha256> {
        // A link that can't be read is still a link: hash it as unresolved rather than fail.
        let text = std::fs::read_link(absolute)
            .map(|text| link_text(&text))
            .unwrap_or_default();
        let mut hasher = Sha256::new();
        // A prefix no regular file's digest input can share with a link's.
        hasher.update(b"cigen-symlink\0");
        hasher.update(text.as_bytes());
        hasher.update([0u8]);
        match self.target(base, absolute)? {
            Target::File(path) => {
                hasher.update(b"file\0");
                hasher.update(slash(&path).as_bytes());
                hasher.update([0u8]);
                let root = self.repo(base)?.root.clone();
                hasher.update(self.content(&root.join(&path))?);
            }
            Target::Directory(path) => {
                hasher.update(b"directory\0");
                hasher.update(slash(&path).as_bytes());
                hasher.update([0u8]);
            }
            Target::Submodule(path) => {
                let pin = &self.links.repo.as_ref().expect("target() loaded it").pins[&path];
                hasher.update(b"submodule\0");
                hasher.update(slash(&path).as_bytes());
                hasher.update([0u8]);
                hasher.update(pin.as_bytes());
            }
            Target::Outside => hasher.update(b"outside\0"),
            Target::Unresolved => hasher.update(b"unresolved\0"),
        }
        // A submodule the link's path goes through (`vendor/lib/src/../../../a`) counts by its
        // pin, checked out or not: a new pin can change where the link leads.
        let repo = self.repo(base)?;
        let through: BTreeSet<PathBuf> = walk(absolute)
            .map(|(_, through)| through)
            .unwrap_or_default()
            .iter()
            .filter_map(|path| submodule_holding(repo, path.strip_prefix(&repo.root).ok()?))
            .collect();
        for path in through {
            hasher.update(b"through\0");
            hasher.update(slash(&path).as_bytes());
            hasher.update([0u8]);
            hasher.update(repo.pins[&path].as_bytes());
        }
        Ok(hasher)
    }

    fn target(&mut self, base: &Path, absolute: &Path) -> Result<Target> {
        let repo = self.repo(base)?;
        let resolved = match std::fs::canonicalize(absolute) {
            Ok(resolved) => resolved,
            Err(_) => {
                // A link through a submodule that isn't checked out doesn't resolve, but its walk
                // names where it goes: a path that exists (out again with `..`), or a path inside
                // the submodule, which names the submodule.
                let Some(lexical) = lexical_target(absolute) else {
                    return Ok(Target::Unresolved);
                };
                match std::fs::canonicalize(&lexical) {
                    Ok(resolved) => resolved,
                    Err(_) => {
                        let Ok(inside) = lexical.strip_prefix(&repo.root) else {
                            return Ok(Target::Unresolved);
                        };
                        if let Some(submodule) = submodule_holding(repo, inside) {
                            return Ok(Target::Submodule(submodule));
                        }
                        // A file a sparse checkout left off the disk: its content is read
                        // from git, as a full checkout's would be from disk.
                        let (root, inside) = (repo.root.clone(), inside.to_path_buf());
                        if crate::tree::is_file(&root, &inside)? {
                            return Ok(Target::File(inside));
                        }
                        return Ok(Target::Unresolved);
                    }
                }
            }
        };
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

    /// The digest of every tracked file `dir` reaches: the files under it, and through links
    /// inside it, the files under the directories they point at, each directory once.
    fn reached(&mut self, dir: &Path) -> Result<Vec<u8>> {
        if let Some(digest) = self.links.reached.get(dir) {
            return Ok(digest.clone());
        }
        let root = self
            .links
            .repo
            .as_ref()
            .expect("target() loaded the repository")
            .root
            .clone();
        let mut visited = BTreeSet::from([dir.to_path_buf()]);
        let mut pending = vec![dir.to_path_buf()];
        let mut files = BTreeMap::new();
        while let Some(next) = pending.pop() {
            for file in self.tracked_under(&next) {
                if files.contains_key(&file) {
                    continue;
                }
                let absolute = root.join(&file);
                let is_link = std::fs::symlink_metadata(&absolute)
                    .map(|metadata| metadata.file_type().is_symlink())
                    .unwrap_or(false);
                let digest = if is_link {
                    if let Target::Directory(target) = self.target(&root, &absolute)?
                        && visited.insert(target.clone())
                    {
                        pending.push(target);
                    }
                    self.link_digest(&root, &absolute)?.finalize().to_vec()
                } else if let Some(digest) = submodule_digest(&root, &file, &absolute)? {
                    // A submodule under the directory counts by its pin, as a listed one does.
                    digest
                } else {
                    self.content(&absolute)?
                };
                files.insert(file, digest);
            }
        }
        let mut hasher = Sha256::new();
        for (file, digest) in &files {
            hasher.update(slash(file).as_bytes());
            hasher.update([0u8]);
            hasher.update(digest);
        }
        let digest = hasher.finalize().to_vec();
        self.links.reached.insert(dir.to_path_buf(), digest.clone());
        Ok(digest)
    }

    /// Tracked files under `dir` (relative to the repository; empty for the root).
    fn tracked_under(&self, dir: &Path) -> Vec<PathBuf> {
        let files = &self.links.repo.as_ref().expect("loaded").files;
        files
            .iter()
            .filter(|file| file.starts_with(dir))
            .cloned()
            .collect()
    }

    fn content(&mut self, absolute: &Path) -> Result<Vec<u8>> {
        if let Some(digest) = self.links.content.get(absolute) {
            return Ok(digest.clone());
        }
        let root = self.links.repo.as_ref().map(|repo| repo.root.clone());
        let left_out = root.as_ref().and_then(|root| {
            let inside = absolute.strip_prefix(root).ok()?;
            absolute
                .symlink_metadata()
                .is_err()
                .then_some((root, inside))
        });
        let digest = match left_out {
            // Left off the disk by a sparse checkout: the bytes git has for it.
            Some((root, inside)) => {
                let bytes = crate::tree::read(root, inside)?.with_context(|| {
                    format!("`{}` is neither on disk nor in git", inside.display())
                })?;
                Sha256::digest(&bytes).to_vec()
            }
            None => content_digest(absolute)?,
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
