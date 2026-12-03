//! A model of the GitHub Actions cache service, as `actions/cache` sees it:
//!
//! - Lookup searches each scope in order (the run's ref, then a pull request's base branch,
//!   then the default branch): the exact key first, then the key as a prefix, then each
//!   restore key as a prefix, newest entry first.
//! - `cache-hit` is `'true'` only for an exact match of the primary key, `'false'` for a
//!   prefix match, and empty on a miss.
//! - Entries are immutable: saving a key that already exists in the scope does nothing.
//! - Saves go to the run's own ref only.
//! - Entries not used for 7 days are evicted.
//! - The version is derived from the cached paths, so a save and a restore of different
//!   paths never see each other.

use crate::db::{CacheEntry, CacheEvent, Db};
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const EVICTION_SECONDS: i64 = 7 * 24 * 60 * 60;

pub struct Cache<'a> {
    pub db: &'a Db,
    pub blobs: &'a Path,
    pub job_row: i64,
    pub now: i64,
}

/// The result of a restore, as the action reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    /// `'true'`, `'false'` or empty, as the `cache-hit` output.
    pub cache_hit: String,
    pub matched_key: Option<String>,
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
        if path.starts_with('/') || path.starts_with('~') || path.contains("..") {
            bail!("mockci only caches paths inside the workspace, got `{path}`");
        }
        if path.contains(['*', '?', '[', '!']) {
            bail!("mockci doesn't support glob patterns in cache paths yet, got `{path}`");
        }
    }
    Ok(paths)
}

pub fn version(paths: &[String]) -> String {
    hex::encode(Sha256::digest(paths.join("\n").as_bytes()))
}

impl Cache<'_> {
    pub fn restore(
        &self,
        workspace: &Path,
        key: &str,
        restore_keys: &[String],
        paths: &[String],
        scopes: &[String],
    ) -> Result<Restored> {
        self.db
            .evict_idle_cache_entries(self.now, EVICTION_SECONDS)?;
        let version = version(paths);
        let found = self.lookup(key, restore_keys, &version, scopes)?;
        let Some(entry) = found else {
            self.record("restore", key, None, None, "miss")?;
            return Ok(Restored {
                cache_hit: String::new(),
                matched_key: None,
            });
        };
        self.db.touch_cache_entry(entry.id, self.now)?;
        for (index, path) in paths.iter().enumerate() {
            let stored = self.blob_path(entry.id, index);
            if stored.exists() {
                copy_tree(&stored, &workspace.join(path))?;
            }
        }
        let exact = entry.key == key;
        let result = if exact { "hit" } else { "partial" };
        self.record("restore", key, Some(&entry.key), Some(&entry.scope), result)?;
        Ok(Restored {
            cache_hit: exact.to_string(),
            matched_key: Some(entry.key),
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

    /// Saves `paths` under `key` in `scope`, unless the key already exists there.
    pub fn save(&self, workspace: &Path, key: &str, paths: &[String], scope: &str) -> Result<()> {
        let version = version(paths);
        if self
            .db
            .find_exact_cache_entry(key, &version, scope)?
            .is_some()
        {
            return self.record("save", key, None, Some(scope), "exists");
        }
        if !paths.iter().any(|path| workspace.join(path).exists()) {
            return self.record("save", key, None, Some(scope), "no-files");
        }
        let id = self.db.insert_cache_entry(key, &version, scope, self.now)?;
        for (index, path) in paths.iter().enumerate() {
            let source = workspace.join(path);
            if source.exists() {
                copy_tree(&source, &self.blob_path(id, index))?;
            }
        }
        self.record("save", key, None, Some(scope), "saved")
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

/// Copies a file or a directory tree, replacing files that exist at the destination.
pub fn copy_tree(source: &Path, destination: &Path) -> Result<()> {
    if source.is_file() {
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(source, destination).with_context(|| {
            format!("copying {} to {}", source.display(), destination.display())
        })?;
        return Ok(());
    }
    for entry in walkdir::WalkDir::new(source) {
        let entry = entry?;
        let target = destination.join(entry.path().strip_prefix(source)?);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&target)?;
        } else {
            copy_tree(entry.path(), &target)?;
        }
    }
    Ok(())
}
