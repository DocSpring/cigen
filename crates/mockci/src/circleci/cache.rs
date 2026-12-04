//! A model of CircleCI's cache, as `restore_cache` and `save_cache` see it:
//!
//! - One scope for the whole project: every branch, and pull requests from the same repository,
//!   read and write the same caches.
//! - `restore_cache` tries each key in order. Each key matches as a prefix, and the most
//!   recently saved match wins.
//! - Caches are immutable: saving a key that exists does nothing.
//! - Caches expire 15 days after they're saved, however often they're read.
//! - A cache restores its files to the paths they were saved from.

use super::template;
use crate::cache::copy_tree;
use crate::db::{CacheEvent, Db};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// The `scope` CircleCI entries have in the shared table, apart from GitHub's refs.
pub const SCOPE: &str = "circleci-project";
const VERSION: &str = "circleci";
pub const EXPIRY_SECONDS: i64 = 15 * 24 * 60 * 60;

/// Where a job's paths resolve: its home, its own `/tmp` and its working directory.
pub struct JobDirs<'a> {
    pub home: &'a Path,
    pub tmp: &'a Path,
    pub working_directory: &'a Path,
}

impl JobDirs<'_> {
    /// How a job names `path`: `~/x` or `/tmp/x`. CircleCI restores a cache to the path it was
    /// saved from, so the next job finds it at the same name.
    fn logical(&self, path: &Path) -> Result<String> {
        if let Ok(rest) = path.strip_prefix(self.tmp) {
            return Ok(format!("/tmp/{}", rest.display()));
        }
        if let Ok(rest) = path.strip_prefix(self.home) {
            return Ok(format!("~/{}", rest.display()));
        }
        bail!(
            "mockci caches only paths under `~` or `/tmp`, got {}",
            path.display()
        )
    }
}

pub struct Cache<'a> {
    pub db: &'a Db,
    pub blobs: &'a Path,
    pub job_row: i64,
    pub now: i64,
    pub dirs: JobDirs<'a>,
}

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
                    copy_tree(&stored, &resolve_path(path, &self.dirs)?)?;
                }
            }
            self.record("restore", key, Some(&entry.key), "hit")?;
            return Ok(Some(entry.key));
        }
        self.record("restore", &keys.join(" "), None, "miss")?;
        Ok(None)
    }

    /// Saves `paths` (already resolved) under `key`, unless a cache with that key exists.
    /// Returns what CircleCI would print.
    pub fn save(&self, key: &str, paths: &[PathBuf]) -> Result<String> {
        self.db
            .expire_cache_entries(SCOPE, self.now, EXPIRY_SECONDS)?;
        if self
            .db
            .find_exact_cache_entry(key, VERSION, SCOPE)?
            .is_some()
        {
            self.record("save", key, None, "exists")?;
            return Ok(format!(
                "Skipping cache generation, cache already exists for key: {key}"
            ));
        }
        let logical = paths
            .iter()
            .map(|path| self.dirs.logical(path))
            .collect::<Result<Vec<_>>>()?;
        if !paths.iter().any(|path| path.exists()) {
            self.record("save", key, None, "no-files")?;
            return Ok(format!("No files to save for key: {key}"));
        }
        let id = self.db.insert_cache_entry(key, VERSION, SCOPE, self.now)?;
        let dir = self.blob_dir(id);
        std::fs::create_dir_all(&dir)?;
        let mut manifest = String::new();
        for (index, (path, logical)) in paths.iter().zip(&logical).enumerate() {
            manifest.push_str(&format!("{logical}\n"));
            if path.exists() {
                copy_tree(path, &dir.join(index.to_string()))?;
            }
        }
        std::fs::write(dir.join("paths"), manifest)?;
        self.record("save", key, None, "saved")?;
        Ok(format!("Stored cache for key: {key}"))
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

/// A cache path as the job would see it: `~/x` under its home, `/tmp/x` in its own `/tmp`,
/// `x` under its working directory. Other absolute paths would reach the host, so they're
/// errors.
pub fn resolve_path(path: &str, dirs: &JobDirs) -> Result<PathBuf> {
    let (home, tmp, working_directory) = (dirs.home, dirs.tmp, dirs.working_directory);
    if path.contains(['*', '?', '[']) {
        bail!("mockci doesn't model glob patterns in cache paths, got `{path}`");
    }
    if path.split('/').any(|part| part == "..") {
        bail!("mockci doesn't model `..` in cache paths, got `{path}`");
    }
    if let Some(rest) = path.strip_prefix("~/") {
        return Ok(home.join(rest));
    }
    if path == "~" {
        return Ok(home.to_path_buf());
    }
    if let Some(rest) = path.strip_prefix("/tmp/") {
        return Ok(tmp.join(rest));
    }
    if path.starts_with('/') {
        bail!(
            "mockci runs steps on the host, so it can't cache the absolute path `{path}`: use a path under `~`, `/tmp` or the working directory"
        );
    }
    Ok(working_directory.join(path))
}

/// The keys of a `restore_cache` step (`key` or `keys`), rendered.
pub fn render_keys(keys: &[String], ctx: &template::Context) -> Result<Vec<String>> {
    keys.iter()
        .map(|key| template::render(key, ctx).with_context(|| format!("in cache key `{key}`")))
        .collect()
}
