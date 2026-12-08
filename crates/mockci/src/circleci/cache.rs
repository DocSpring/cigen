//! A model of CircleCI's cache, as `restore_cache` and `save_cache` see it:
//!
//! - One scope for the whole project: every branch, and pull requests from the same repository,
//!   read and write the same caches.
//! - `restore_cache` tries each key in order. Each key matches as a prefix, and the most
//!   recently saved match wins.
//! - Caches are immutable: saving a key that exists does nothing.
//! - Caches expire 15 days after they're saved, however often they're read.
//! - A cache restores its files to the paths they were saved from.
//! - A save that fails partway stores nothing: the key exists only once every file is in.

use super::job::StepResult;
use super::paths::JobDirs;
use super::template;
use crate::cache::copy_tree;
use crate::db::{CacheEvent, Db};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// The `scope` CircleCI entries have in the shared table, apart from GitHub's refs.
pub const SCOPE: &str = "circleci-project";
const VERSION: &str = "circleci";
pub const EXPIRY_SECONDS: i64 = 15 * 24 * 60 * 60;

pub struct Cache<'a> {
    pub db: &'a Db,
    pub blobs: &'a Path,
    pub job_row: i64,
    pub now: i64,
    pub dirs: JobDirs<'a>,
    /// When the job started, on the host's clock: a host `/tmp` path changed since then was
    /// written by one of its steps.
    pub started: std::time::SystemTime,
}

/// How far before a job's start a host file's time may be and still count as the job's
/// write: more than any filesystem's timestamp granularity, far less than a stale path's age.
const MTIME_SLACK: std::time::Duration = std::time::Duration::from_secs(2);

impl Cache<'_> {
    /// Restores the newest cache matching the first key that matches anything. Returns the
    /// key it restored, if any.
    pub fn restore(&self, keys: &[String]) -> Result<Option<String>> {
        self.db
            .expire_cache_entries(SCOPE, self.now, EXPIRY_SECONDS)?;
        for key in keys {
            let Some(entry) = self.db.find_prefix_cache_entry(key, VERSION, SCOPE)? else {
                continue;
            };
            let dir = self.blob_dir(entry.id);
            let manifest = std::fs::read_to_string(dir.join("paths"))?;
            for (index, path) in manifest.lines().enumerate() {
                let stored = dir.join(index.to_string());
                if stored.exists() {
                    let target = resolve_path(path, &self.dirs)?;
                    let root = if target.starts_with(self.dirs.tmp) {
                        self.dirs.tmp
                    } else {
                        self.dirs.home
                    };
                    copy_tree(&stored, &target, root)?;
                }
            }
            self.record("restore", key, Some(&entry.key), "hit")?;
            return Ok(Some(entry.key));
        }
        self.record("restore", &keys.join(" "), None, "miss")?;
        Ok(None)
    }

    /// Saves `paths` (already resolved) under `key`, unless a cache with that key exists.
    /// Returns what CircleCI would print, and fails the step if a path can't be copied.
    pub fn save(&self, key: &str, paths: &[PathBuf]) -> Result<StepResult> {
        self.db
            .expire_cache_entries(SCOPE, self.now, EXPIRY_SECONDS)?;
        if self
            .db
            .find_exact_cache_entry(key, VERSION, SCOPE)?
            .is_some()
        {
            self.record("save", key, None, "exists")?;
            return Ok(StepResult::ok(format!(
                "Skipping cache generation, cache already exists for key: {key}"
            )));
        }
        let logical = paths
            .iter()
            .map(|path| self.dirs.logical(path))
            .collect::<Result<Vec<_>>>()?;
        for (path, logical) in paths.iter().zip(&logical) {
            if logical.starts_with("/tmp/") && !path.exists() && self.changed_on_host(logical) {
                bail!(
                    "`save_cache` of `{logical}`: the job's /tmp has no `{logical}`, but the host's does, so a step wrote to the host. Steps reach the job's /tmp through `${{MOCKCI_TMP:-/tmp}}`"
                );
            }
        }
        if !paths.iter().any(|path| path.exists()) {
            self.record("save", key, None, "no-files")?;
            return Ok(StepResult::ok(format!("No files to save for key: {key}")));
        }
        // Copy everything first, and write the key only once it's all there: a save that fails
        // partway leaves no entry, so nothing restores half a cache.
        let staging = self
            .blobs
            .join(format!("circleci-staging-{}", self.job_row));
        let _ = std::fs::remove_dir_all(&staging);
        if let Err(error) = self.stage(paths, &logical, &staging) {
            let _ = std::fs::remove_dir_all(&staging);
            self.record("save", key, None, "failed")?;
            return Ok(StepResult::failed(format!(
                "Error saving cache for key {key}, so nothing was stored: {error:#}"
            )));
        }
        let id = self.db.insert_cache_entry(key, VERSION, SCOPE, self.now)?;
        std::fs::rename(&staging, self.blob_dir(id))?;
        self.record("save", key, None, "saved")?;
        Ok(StepResult::ok(format!("Stored cache for key: {key}")))
    }

    /// Copies `paths` and their manifest into `dir`.
    fn stage(&self, paths: &[PathBuf], logical: &[String], dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        let mut manifest = String::new();
        for (index, (path, logical)) in paths.iter().zip(logical).enumerate() {
            manifest.push_str(&format!("{logical}\n"));
            if path.exists() {
                copy_tree(path, &dir.join(index.to_string()), self.blobs)?;
            }
        }
        std::fs::write(dir.join("paths"), manifest)?;
        Ok(())
    }

    /// Whether anything at or under the host's `path` changed after the job started (a step
    /// wrote it), rather than being left there by something else.
    /// The newest change anywhere under `path` counts: a write deep inside an old directory
    /// changes only its own parent's time.
    /// File times come from a coarser clock than `SystemTime::now()` (Linux stamps files with
    /// the kernel's coarse clock, a tick behind), so a file a step wrote just after the job
    /// started can look older than the start. Anything changed within `MTIME_SLACK` before
    /// the start counts as the job's.
    fn changed_on_host(&self, path: &str) -> bool {
        let since = self.started - MTIME_SLACK;
        walkdir::WalkDir::new(path)
            .into_iter()
            .filter_map(Result::ok)
            .filter_map(|entry| entry.metadata().ok()?.modified().ok())
            .any(|modified| modified >= since)
    }

    fn blob_dir(&self, id: i64) -> PathBuf {
        self.blobs.join(format!("circleci-{id}"))
    }

    fn record(&self, action: &str, key: &str, matched: Option<&str>, result: &str) -> Result<()> {
        self.db.record_cache_event(
            self.job_row,
            &CacheEvent {
                action: action.to_string(),
                key: key.to_string(),
                matched_key: matched.map(str::to_string),
                scope: Some(SCOPE.to_string()),
                result: result.to_string(),
            },
        )
    }
}

/// A cache path as the job would see it (`paths.rs`).
pub fn resolve_path(path: &str, dirs: &JobDirs) -> Result<PathBuf> {
    if path.contains(['*', '?', '[']) {
        bail!("mockci doesn't model glob patterns in cache paths, got `{path}`");
    }
    dirs.resolve(path, "the cache path")
}

/// The keys of a `restore_cache` step (`key` or `keys`), rendered.
pub fn render_keys(keys: &[String], ctx: &template::Context) -> Result<Vec<String>> {
    keys.iter()
        .map(|key| template::render(key, ctx).with_context(|| format!("in cache key `{key}`")))
        .collect()
}
