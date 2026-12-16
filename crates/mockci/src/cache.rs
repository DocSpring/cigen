//! A model of the GitHub Actions cache service, as `actions/cache` sees it:
//!
//! - Lookup searches each scope in order (the run's ref, then a pull request's base branch,
//!   then the default branch): the exact key first, then the key as a prefix, then each
//!   restore key as a prefix, newest entry first.
//! - `cache-hit` is `'true'` only for an exact match of the primary key, `'false'` for a
//!   prefix match, and empty on a miss.
//! - Entries are immutable: saving a key that already exists in the scope does nothing.
//! - Saves go to the run's own ref only.
//! - Entries not used for 7 days are evicted. A `lookup-only` restore reports what it found
//!   without copying files, and counts as a use like a restore (GitHub doesn't document
//!   whether it does).
//! - The version is derived from the cached paths, so a save and a restore of different
//!   paths never see each other. On a Windows runner it's another unless the step sets
//!   `enableCrossOsArchive`, as `actions/cache` adds `windows-only` to it, so a Windows job
//!   restores a Linux job's entry only with it.
//! - A path is relative to the workspace, or to the job's home directory when it starts
//!   with `~/`. `actions/cache` stores a `~/` path relative to the saving job's workspace, so
//!   on a Windows runner (whose workspace is `D:\\a\\<repo>\\<repo>`) an entry a GitHub-hosted
//!   Linux or macOS job saved lands three folders above the workspace, in `D:\\`, not in the
//!   home. On macOS it lands in the home. One any other runner saved lands elsewhere on both.
//!   On Linux it lands in the home, as mockci has always modelled.

use crate::db::{CacheEntry, CacheEvent, Db};
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The warning `actions/cache/save` gives when none of its paths exists, and saves nothing.
pub const CACHE_PATH_MISSING: &str = "Warning: Path Validation Error: Path(s) specified in the action for caching do(es) not exist, hence no cache is being saved.";

pub const EVICTION_SECONDS: i64 = 7 * 24 * 60 * 60;

pub struct Cache<'a> {
    pub db: &'a Db,
    pub blobs: &'a Path,
    pub job_row: i64,
    pub now: i64,
    pub workspace: &'a Path,
    pub home: &'a Path,
    /// Whether the job runs on Windows.
    pub windows: bool,
    /// Whether the job runs on macOS.
    pub macos: bool,
    /// Whether the job's workspace is three folders under its home, as on a GitHub-hosted
    /// Linux or macOS runner.
    pub hosted_unix: bool,
    /// Whether this job's entries are its OS's alone: a Windows job's without
    /// `enableCrossOsArchive`.
    pub windows_only: bool,
}

/// The result of a restore, as the action reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    /// `'true'`, `'false'` or empty, as the `cache-hit` output.
    pub cache_hit: String,
    pub matched_key: Option<String>,
    /// Why the entry was found but couldn't be written (a home the job can't write): GitHub's
    /// action warns and reports a miss, and the step still succeeds.
    pub failed: Option<String>,
}

pub fn parse_paths(input: &str) -> Result<Vec<String>> {
    let paths: Vec<String> = input
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    if paths.is_empty() {
        bail!("actions/cache needs a `path`");
    }
    for path in &paths {
        if !plain_relative(path.strip_prefix("~/").unwrap_or(path)) {
            bail!("mockci only caches paths inside the workspace or under `~/`, got `{path}`");
        }
        if path.contains(['*', '?', '[', '!']) {
            bail!("mockci doesn't support glob patterns in cache paths yet, got `{path}`");
        }
    }
    Ok(paths)
}

/// A non-empty relative path made only of plain names: no root, `~`, `.` or `..` parts, and no
/// empty part (`a//b`), so it can't reach outside the directory it's joined to.
fn plain_relative(path: &str) -> bool {
    let path = path.strip_suffix('/').unwrap_or(path);
    !path.is_empty()
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != ".." && !part.starts_with('~'))
}

pub fn version(paths: &[String], windows_only: bool) -> String {
    let mut text = paths.join("\n");
    if windows_only {
        text.push_str("\nwindows-only");
    }
    hex::encode(Sha256::digest(text.as_bytes()))
}

impl Cache<'_> {
    /// The same cache for a step that sets `enableCrossOsArchive` to `cross_os`.
    pub fn cross_os(mut self, cross_os: bool) -> Self {
        self.windows_only &= !cross_os;
        self
    }

    /// Looks the key up and, unless `lookup_only`, copies the entry's files to their paths.
    pub fn restore(
        &self,
        key: &str,
        restore_keys: &[String],
        paths: &[String],
        scopes: &[String],
        lookup_only: bool,
    ) -> Result<Restored> {
        let action = if lookup_only { "lookup" } else { "restore" };
        self.db
            .evict_idle_cache_entries(self.now, EVICTION_SECONDS)?;
        let version = version(paths, self.windows_only);
        let found = self.lookup(key, restore_keys, &version, scopes)?;
        let Some(entry) = found else {
            self.record(action, key, None, None, "miss")?;
            return Ok(Restored {
                cache_hit: String::new(),
                matched_key: None,
                failed: None,
            });
        };
        self.db.touch_cache_entry(entry.id, self.now)?;
        for (index, path) in paths.iter().enumerate() {
            let stored = self.blob_path(entry.id, index);
            let (destination, root) = self.landing(path, &stored);
            if !lookup_only
                && stored.exists()
                && let Err(error) = copy_tree(&stored, &destination, &root)
            {
                if error.downcast_ref::<Escape>().is_some() {
                    return Err(error);
                }
                self.record(action, key, Some(&entry.key), Some(&entry.scope), "failed")?;
                return Ok(Restored {
                    cache_hit: String::new(),
                    matched_key: None,
                    failed: Some(format!("{error:#}")),
                });
            }
        }
        let exact = entry.key == key;
        let result = if exact { "hit" } else { "partial" };
        self.record(action, key, Some(&entry.key), Some(&entry.scope), result)?;
        Ok(Restored {
            cache_hit: exact.to_string(),
            matched_key: Some(entry.key),
            failed: None,
        })
    }

    fn lookup(
        &self,
        key: &str,
        restore_keys: &[String],
        version: &str,
        scopes: &[String],
    ) -> Result<Option<CacheEntry>> {
        for scope in scopes {
            if let Some(entry) = self.db.find_exact_cache_entry(key, version, scope)? {
                return Ok(Some(entry));
            }
            for prefix in std::iter::once(key).chain(restore_keys.iter().map(String::as_str)) {
                if let Some(entry) = self.db.find_prefix_cache_entry(prefix, version, scope)? {
                    return Ok(Some(entry));
                }
            }
        }
        Ok(None)
    }

    /// Saves `paths` under `key` in `scope`, unless the key already exists there or none of the
    /// paths exists (GitHub's `actions/cache/save` then saves nothing, with a warning). Says
    /// what it did, as the step's log.
    pub fn save(&self, key: &str, paths: &[String], scope: &str) -> Result<&'static str> {
        let version = version(paths, self.windows_only);
        if self
            .db
            .find_exact_cache_entry(key, &version, scope)?
            .is_some()
        {
            self.record("save", key, None, Some(scope), "exists")?;
            return Ok("cache not saved: the key already exists");
        }
        if !paths.iter().any(|path| self.resolve(path).exists()) {
            self.record("save", key, None, Some(scope), "no-files")?;
            return Ok(CACHE_PATH_MISSING);
        }
        let id = self.db.insert_cache_entry(key, &version, scope, self.now)?;
        for (index, path) in paths.iter().enumerate() {
            let source = self.resolve(path);
            if source.exists() {
                let blob = self.blob_path(id, index);
                copy_tree(&source, &blob, self.blobs)?;
                if self.hosted_unix {
                    std::fs::write(hosted_marker(&blob), "")?;
                }
            }
        }
        self.record("save", key, None, Some(scope), "saved")?;
        Ok("cache saved")
    }

    /// Where a cached path is on the runner.
    fn resolve(&self, path: &str) -> PathBuf {
        match path.strip_prefix("~/") {
            Some(rest) => self.home.join(rest),
            None => self.workspace.join(path),
        }
    }

    /// Where a restore of `path` from the stored copy `stored` writes it, and the directory it
    /// must stay inside. On Windows, a `~/` path lands three folders above the workspace when
    /// a GitHub-hosted Linux or macOS job saved it; on macOS, in the home. Any other job's lands
    /// in a folder nothing reads, where the saving runner's own layout would put it. Linux
    /// restores to the home as before.
    fn landing(&self, path: &str, stored: &Path) -> (PathBuf, PathBuf) {
        match path.strip_prefix("~/") {
            Some(rest) if self.windows => {
                let drive = self
                    .workspace
                    .ancestors()
                    .nth(3)
                    .unwrap_or(self.workspace)
                    .to_path_buf();
                let base = if hosted_marker(stored).exists() {
                    drive.clone()
                } else {
                    drive.join("elsewhere")
                };
                (base.join(rest), drive)
            }
            // A hosted Mac's workspace is three folders under its home too: a hosted Linux
            // job's entry lands in the home, and any other's elsewhere.
            Some(rest) if self.macos && !hosted_marker(stored).exists() => (
                self.home.join("elsewhere").join(rest),
                self.home.to_path_buf(),
            ),
            _ => (self.resolve(path), self.root(path).to_path_buf()),
        }
    }

    /// The directory a restore of `path` must stay inside: the job's home or its workspace.
    fn root(&self, path: &str) -> &Path {
        if path.starts_with("~/") {
            self.home
        } else {
            self.workspace
        }
    }

    fn blob_path(&self, id: i64, index: usize) -> PathBuf {
        self.blobs.join(id.to_string()).join(index.to_string())
    }

    fn record(
        &self,
        action: &str,
        key: &str,
        matched: Option<&str>,
        scope: Option<&str>,
        result: &str,
    ) -> Result<()> {
        self.db.record_cache_event(
            self.job_row,
            &CacheEvent {
                action: action.to_string(),
                key: key.to_string(),
                matched_key: matched.map(str::to_string),
                scope: scope.map(str::to_string),
                result: result.to_string(),
            },
        )
    }
}

/// The file beside a stored path that says a GitHub-hosted Linux or macOS job saved it.
fn hosted_marker(blob: &Path) -> PathBuf {
    let mut name = blob.as_os_str().to_owned();
    name.push(".hosted-unix");
    PathBuf::from(name)
}

/// mockci's refusal to write through a symlink out of a job's directory: a guard on the
/// simulator itself, so it fails the run rather than reading as a failed restore.
#[derive(Debug)]
pub struct Escape(String);

impl std::fmt::Display for Escape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Escape {}

/// Copies a file or a directory tree to `destination`, which must stay inside `root` (a job's
/// workspace or directory, or the cache's own store), replacing files that exist there.
/// Symlinks are copied as symlinks, never followed, as tar does for caches. Nothing is written
/// through a symlink: a symlink at the destination is replaced, and the destination's nearest
/// existing ancestor, and each entry's parent, must resolve inside `root`.
pub fn copy_tree(source: &Path, destination: &Path, root: &Path) -> Result<()> {
    let metadata = std::fs::symlink_metadata(source)
        .with_context(|| format!("reading {}", source.display()))?;
    std::fs::create_dir_all(root)?;
    let root = root
        .canonicalize()
        .with_context(|| format!("resolving {}", root.display()))?;
    let inside = |path: &Path| -> Result<()> {
        let existing = path
            .ancestors()
            .find(|ancestor| ancestor.symlink_metadata().is_ok())
            .context("a path with no existing ancestor")?;
        if !existing.canonicalize()?.starts_with(&root) {
            return Err(anyhow::Error::new(Escape(format!(
                "writing {} would go through a symlink to outside {}",
                path.display(),
                root.display()
            ))));
        }
        Ok(())
    };
    // Check before removing anything: a symlink at the destination is replaced only when its
    // directory is inside `root`.
    if destination
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        inside(destination.parent().context("a destination has a parent")?)?;
        std::fs::remove_file(destination)?;
    }
    inside(destination)?;
    if !metadata.is_dir() {
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        return copy_entry(source, destination, metadata.file_type().is_symlink());
    }
    std::fs::create_dir_all(destination)?;
    // Directories come before their contents, so each entry's parent exists by the time it's
    // copied, and is checked first.
    for entry in walkdir::WalkDir::new(source).min_depth(1) {
        let entry = entry?;
        let target = destination.join(entry.path().strip_prefix(source)?);
        inside(target.parent().context("a copied entry has a parent")?)?;
        if entry.file_type().is_dir() {
            if target
                .symlink_metadata()
                .is_ok_and(|m| m.file_type().is_symlink())
            {
                std::fs::remove_file(&target)?;
            }
            std::fs::create_dir_all(&target)?;
        } else {
            copy_entry(entry.path(), &target, entry.file_type().is_symlink())?;
        }
    }
    Ok(())
}

/// Copies one file or symlink, replacing whatever file or symlink is at `target` rather than
/// writing through it. A FIFO, socket or device is refused: copying one would block or read
/// endlessly.
fn copy_entry(source: &Path, target: &Path, is_symlink: bool) -> Result<()> {
    if !is_symlink && !std::fs::symlink_metadata(source)?.is_file() {
        bail!(
            "mockci caches only files, directories and symlinks, and {} is none of them (a FIFO, socket or device)",
            source.display()
        );
    }
    if let Ok(existing) = target.symlink_metadata()
        && !existing.is_dir()
    {
        std::fs::remove_file(target)?;
    }
    if is_symlink {
        let link = std::fs::read_link(source)?;
        symlink(&link, target)
            .with_context(|| format!("linking {} to {}", target.display(), link.display()))?;
    } else {
        std::fs::copy(source, target)
            .with_context(|| format!("copying {} to {}", source.display(), target.display()))?;
    }
    Ok(())
}

// mockci runs only on Unix, but it builds on Windows too: cigen's tests depend on it, and its
// Windows CI job builds them.
#[cfg(unix)]
fn symlink(link: &Path, target: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(link, target)
}

#[cfg(not(unix))]
fn symlink(_link: &Path, _target: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("mockci runs only on Unix"))
}

#[cfg(test)]
mod tests {
    use super::copy_tree;

    #[test]
    fn a_symlink_outside_root_is_refused_and_left_in_place() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        std::fs::write(&source, "x").unwrap();
        let victim = outside.path().join("victim");
        std::os::unix::fs::symlink("anywhere", &victim).unwrap();
        let error = copy_tree(&source, &victim, root.path()).unwrap_err();
        assert!(format!("{error:#}").contains("outside"), "{error:#}");
        assert!(victim.symlink_metadata().unwrap().file_type().is_symlink());
    }
}
