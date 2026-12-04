//! Hashing files: the per-file digest (with an in-memory and an optional on-disk cache), and
//! listing the files a pattern matches.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Digests files by path relative to the project, each file read at most once.
pub struct FileHasher {
    cache: BTreeMap<PathBuf, Vec<u8>>,
    persistent: Option<HashCache>,
}

impl FileHasher {
    pub fn new(persistent: Option<HashCache>) -> Self {
        Self {
            cache: BTreeMap::new(),
            persistent,
        }
    }

    /// Writes the on-disk cache, if there is one.
    pub fn save(self) -> Result<()> {
        match self.persistent {
            Some(cache) => cache.save(),
            None => Ok(()),
        }
    }

    pub fn hash_file(&mut self, absolute: &Path, relative: &Path) -> Result<Vec<u8>> {
        if let Some(bytes) = self.cache.get(relative) {
            return Ok(bytes.clone());
        }

        let metadata = fs::metadata(absolute)
            .with_context(|| format!("Failed to read metadata for {}", absolute.display()))?;

        if let Some(cache) = &self.persistent
            && let Some(bytes) = cache.lookup(relative, &metadata)?
        {
            self.cache.insert(relative.to_path_buf(), bytes.clone());
            return Ok(bytes);
        }

        let file = File::open(absolute)
            .with_context(|| format!("Failed to open file for hashing: {}", absolute.display()))?;
        let mut reader = BufReader::new(file);
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 1024 * 64];

        loop {
            let read = reader
                .read(&mut buffer)
                .with_context(|| format!("Failed to read {}", absolute.display()))?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }

        let digest = hasher.finalize().to_vec();
        if let Some(cache) = &mut self.persistent {
            cache.store(relative, &metadata, &digest);
        }
        self.cache.insert(relative.to_path_buf(), digest.clone());
        Ok(digest)
    }
}

/// File digests kept between runs, keyed by path and checked against size and mtime.
#[derive(Default)]
pub struct HashCache {
    path: PathBuf,
    entries: BTreeMap<String, CacheEntry>,
}

#[derive(Serialize, Deserialize)]
struct CacheEntry {
    modified: u64,
    size: u64,
    hash: String,
}

impl HashCache {
    pub fn load(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("Failed to create cache directory {}", parent.display())
            })?;
        }

        let entries = if path.exists() {
            let file = File::open(path)
                .with_context(|| format!("Failed to open cache file {}", path.display()))?;
            serde_json::from_reader(BufReader::new(file))
                .with_context(|| format!("Failed to parse cache file {}", path.display()))?
        } else {
            BTreeMap::new()
        };

        Ok(Self {
            path: path.to_path_buf(),
            entries,
        })
    }

    fn lookup(&self, relative: &Path, metadata: &fs::Metadata) -> Result<Option<Vec<u8>>> {
        let (modified, size) = signature(metadata);
        let key = relative.to_string_lossy();
        if let Some(entry) = self.entries.get(key.as_ref())
            && entry.modified == modified
            && entry.size == size
        {
            return Ok(Some(hex::decode(&entry.hash)?));
        }
        Ok(None)
    }

    fn store(&mut self, relative: &Path, metadata: &fs::Metadata, hash: &[u8]) {
        let (modified, size) = signature(metadata);
        self.entries.insert(
            relative.to_string_lossy().to_string(),
            CacheEntry {
                modified,
                size,
                hash: hex::encode(hash),
            },
        );
    }

    fn save(self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("Failed to create cache directory {}", parent.display())
            })?;
        }
        let mut file = File::create(&self.path)
            .with_context(|| format!("Failed to create cache file {}", self.path.display()))?;
        serde_json::to_writer_pretty(&mut file, &self.entries)
            .with_context(|| format!("Failed to write cache file {}", self.path.display()))?;
        Ok(())
    }
}

/// `(modified seconds, size)`, what decides whether a cached digest still holds.
fn signature(metadata: &fs::Metadata) -> (u64, u64) {
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    (modified, metadata.len())
}
