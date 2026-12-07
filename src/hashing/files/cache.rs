//! The on-disk cache of file digests (`cigen hash --cache`).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// File digests kept between runs, keyed by path and checked against the file's
/// [`Signature`]. A key is the file's absolute path under the checkout's root, not its path
/// relative to it: a cache two checkouts share (a `--cache` outside the checkout, such as
/// `/tmp`) would otherwise give one checkout's digest to a file of the other with the same path,
/// size and mtime, a false skip.
///
/// An entry is trusted only when the file's mtime (and ctime, where there is one) is older than
/// the cache file's own mtime, git's rule for a racily clean index entry (#394): a file changed
/// in the same clock tick as it was hashed keeps its mtime and size, so its signature can't tell
/// the change, and it's hashed again. The cache file's mtime comes from the same clock, at the
/// same granularity, as the files'.
#[derive(Default)]
pub struct HashCache {
    path: PathBuf,
    /// The checkout's root, as `std::fs::canonicalize` gives it.
    root: PathBuf,
    entries: BTreeMap<String, CacheEntry>,
    /// The cache file's mtime when it was loaded, in nanoseconds; 0 without one, so no entry is
    /// trusted.
    written: u128,
}

/// The cache file's format. A file with another version, or one that doesn't parse, is an empty
/// cache: a CI cache restored from an older cigen hashes every file again, never fails.
const VERSION: u32 = 2;

/// The cache file: its format's version, and the entries by key.
#[derive(Serialize, Deserialize)]
struct CacheFile {
    version: u32,
    entries: BTreeMap<String, CacheEntry>,
}

#[derive(Serialize, Deserialize)]
struct CacheEntry {
    #[serde(flatten)]
    signature: Signature,
    hash: String,
}

/// What decides whether a cached digest still holds: the file's size, mtime and, where the
/// platform has them, ctime and inode (a file replaced by another, as a checkout may do, has a
/// new inode; a write changes the ctime even when the mtime is set back). Times in nanoseconds,
/// as strings: JSON numbers lose precision past 2^53.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
struct Signature {
    size: u64,
    modified_ns: String,
    changed_ns: String,
    inode: u64,
}

impl HashCache {
    /// The cache at `path`, for files under `root`.
    pub fn load(path: &Path, root: &Path) -> Result<Self> {
        let root = fs::canonicalize(root)
            .with_context(|| format!("Failed to resolve {}", root.display()))?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("Failed to create cache directory {}", parent.display())
            })?;
        }

        // A cache that can't be read (missing, from an older cigen, of another version, or cut
        // short) is an empty one: every file is hashed again, the safe direction.
        let (entries, written) = match File::open(path) {
            Ok(file) => {
                let written = file
                    .metadata()
                    .ok()
                    .and_then(|metadata| metadata.modified().ok())
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |duration| duration.as_nanos());
                match serde_json::from_reader::<_, CacheFile>(BufReader::new(file)) {
                    Ok(cache) if cache.version == VERSION => (cache.entries, written),
                    Ok(cache) => {
                        tracing::debug!(
                            "Ignoring hash cache {}: version {}, not {VERSION}",
                            path.display(),
                            cache.version
                        );
                        (BTreeMap::new(), 0)
                    }
                    Err(error) => {
                        tracing::debug!("Ignoring hash cache {}: {error}", path.display());
                        (BTreeMap::new(), 0)
                    }
                }
            }
            Err(_) => (BTreeMap::new(), 0),
        };

        Ok(Self {
            path: path.to_path_buf(),
            root,
            entries,
            written,
        })
    }

    pub(super) fn lookup(
        &self,
        relative: &Path,
        metadata: &fs::Metadata,
    ) -> Result<Option<Vec<u8>>> {
        if let Some(entry) = self.entries.get(&self.key(relative))
            && entry.signature == signature(metadata)
            && self.settled(metadata)
        {
            return Ok(Some(hex::decode(&entry.hash)?));
        }
        Ok(None)
    }

    /// Whether the file's mtime and ctime are older than the cache file's, so a change made
    /// after it was hashed shows in its signature (see [`HashCache`]).
    fn settled(&self, metadata: &fs::Metadata) -> bool {
        let (modified, changed) = times(metadata);
        modified < self.written && changed.is_none_or(|changed| changed < self.written)
    }

    pub(super) fn store(&mut self, relative: &Path, metadata: &fs::Metadata, hash: &[u8]) {
        self.entries.insert(
            self.key(relative),
            CacheEntry {
                signature: signature(metadata),
                hash: hex::encode(hash),
            },
        );
    }

    /// `relative`'s key: its absolute path under the root.
    fn key(&self, relative: &Path) -> String {
        self.root.join(relative).to_string_lossy().into_owned()
    }

    pub(super) fn save(self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("Failed to create cache directory {}", parent.display())
            })?;
        }
        // Written whole, then renamed into place: a run reading the cache meanwhile (another
        // job, a concurrent test) sees the old file or the new one, never half of one.
        let temporary = self
            .path
            .with_extension(format!("tmp.{}", std::process::id()));
        let mut file = File::create(&temporary)
            .with_context(|| format!("Failed to create cache file {}", temporary.display()))?;
        let cache = CacheFile {
            version: VERSION,
            entries: self.entries,
        };
        serde_json::to_writer_pretty(&mut file, &cache)
            .with_context(|| format!("Failed to write cache file {}", temporary.display()))?;
        drop(file);
        fs::rename(&temporary, &self.path).with_context(|| {
            format!(
                "Failed to move {} to {}",
                temporary.display(),
                self.path.display()
            )
        })
    }
}

/// The file's mtime, and its ctime where the platform has one, in nanoseconds.
fn times(metadata: &fs::Metadata) -> (u128, Option<u128>) {
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_nanos());
    #[cfg(unix)]
    let changed = {
        use std::os::unix::fs::MetadataExt;
        u128::try_from(metadata.ctime()).ok().map(|seconds| {
            seconds * 1_000_000_000 + u128::try_from(metadata.ctime_nsec()).unwrap_or(0)
        })
    };
    #[cfg(not(unix))]
    let changed = None;
    (modified, changed)
}

fn signature(metadata: &fs::Metadata) -> Signature {
    let (modified, changed) = times(metadata);
    #[cfg(unix)]
    let inode = std::os::unix::fs::MetadataExt::ino(metadata);
    #[cfg(not(unix))]
    let inode = 0;
    Signature {
        size: metadata.len(),
        modified_ns: modified.to_string(),
        changed_ns: changed.map_or_else(String::new, |changed| changed.to_string()),
        inode,
    }
}

#[cfg(test)]
mod tests;
