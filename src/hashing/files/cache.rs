//! The on-disk cache of file digests (`cigen hash --cache`).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

/// File digests kept between runs, keyed by path and checked against the file's
/// [`Signature`]. A key is the file's absolute path under the checkout's root, not its path
/// relative to it: a cache two checkouts share (a `--cache` outside the checkout, such as
/// `/tmp`) would otherwise give one checkout's digest to a file of the other with the same path,
/// size and mtime, a false skip.
///
/// A file changed in the same clock tick as it was hashed keeps its mtime, ctime and size, so
/// its signature can't show the change (#394). So the cache never keeps an entry whose file's
/// mtime or ctime is within [`RACY_WINDOW_NS`] of the run's start, read from the filesystems'
/// own clocks (the mtime of a file made when the cache is loaded, in the cache's directory and
/// in the checkout's git directory, the earlier of the two): such a file is hashed again next
/// time, and kept once it has settled. At load, an entry not older than the cache file itself,
/// by the same window, is dropped too, so one written another way can't be carried forward by
/// a later save and then trusted.
pub struct HashCache {
    path: PathBuf,
    /// The checkout's root, as `std::fs::canonicalize` gives it.
    root: PathBuf,
    entries: BTreeMap<String, CacheEntry>,
    /// When this run started, in nanoseconds: the earlier of the cache's and the checkout's
    /// filesystem clocks (`clock::run_start`).
    started: u128,
    /// How close to `started` (or, at load, to the cache file's mtime) a file's time may be and
    /// still count as racy.
    window: u128,
}

/// How close to the run's start a file's mtime or ctime counts as racy: one second, so a
/// checkout on a filesystem with coarser timestamps than the cache's (whole seconds on HFS+ or
/// ext3) is covered too. In a checkout-then-hash flow almost no file is that new.
pub(crate) const RACY_WINDOW_NS: u128 = 1_000_000_000;

/// The cache file's format. A file with another version, or one that doesn't parse, is an empty
/// cache: a CI cache restored from an older cigen hashes every file again, never fails.
const VERSION: u32 = 3;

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
    /// What else the digest was computed under (the file's mode and attributes, `objects.rs`):
    /// a `.gitattributes` or filter change leaves the file's signature as it was.
    salt: String,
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

impl Signature {
    /// Whether the file's times are older than `against` by more than `window`. A time that
    /// doesn't parse isn't.
    fn settled(&self, against: u128, window: u128) -> bool {
        let older = |time: &str| {
            time.parse::<u128>()
                .is_ok_and(|time| time.saturating_add(window) < against)
        };
        older(&self.modified_ns) && (self.changed_ns.is_empty() || older(&self.changed_ns))
    }
}

impl HashCache {
    /// The cache at `path`, for files under `root`.
    pub fn load(path: &Path, root: &Path) -> Result<Self> {
        Self::load_with_window(path, root, RACY_WINDOW_NS)
    }

    /// As [`Self::load`], with `window` as the racy window (the tests' is shorter).
    pub(super) fn load_with_window(path: &Path, root: &Path, window: u128) -> Result<Self> {
        Self::load_skewed(path, root, window, 0)
    }

    /// As [`Self::load_with_window`], with `skew` nanoseconds added to every time read on the
    /// cache's filesystem: the tests' way to put its clock ahead of the checkout's.
    pub(super) fn load_skewed(path: &Path, root: &Path, window: u128, skew: u128) -> Result<Self> {
        let root = fs::canonicalize(root)
            .with_context(|| format!("Failed to resolve {}", root.display()))?;
        let parent = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create cache directory {}", parent.display()))?;
        // The run's start by the filesystems' own clocks: the files' times come from the
        // checkout's, and the cache file's from the cache's.
        let cache_now = clock::filesystem_now(parent).map(|now| now + skew);
        let started = clock::run_start(
            cache_now,
            clock::filesystem_now(&clock::checkout_clock_dir(&root)),
        );

        // A cache that can't be read (missing, from an older cigen, of another version, or cut
        // short) is an empty one: every file is hashed again, the safe direction.
        let (mut entries, written) = match File::open(path) {
            Ok(file) => {
                let written = file
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .map_or(0, |time| clock::nanos(time) + skew);
                (read(path, file), written)
            }
            Err(_) => (BTreeMap::new(), 0),
        };
        // Compared with the earlier of the cache file's mtime and the run's start, so a cache
        // clock ahead of the checkout's can't make an entry look settled either.
        let against = written.min(started);
        entries.retain(|_, entry| entry.signature.settled(against, window));

        Ok(Self {
            path: path.to_path_buf(),
            root,
            entries,
            started,
            window,
        })
    }

    /// The cached digest of `relative`, if its file's signature and `salt` are the ones
    /// cached. A digest that doesn't decode is a miss.
    pub(super) fn lookup(
        &self,
        relative: &Path,
        metadata: &fs::Metadata,
        salt: &str,
    ) -> Option<Vec<u8>> {
        let entry = self.entries.get(&self.key(relative))?;
        if entry.signature != signature(metadata) || entry.salt != salt {
            return None;
        }
        hex::decode(&entry.hash).ok()
    }

    /// Keeps `relative`'s digest, unless its file is too new for its signature to show a change
    /// made in the same tick (see [`HashCache`]).
    pub(super) fn store(
        &mut self,
        relative: &Path,
        metadata: &fs::Metadata,
        salt: &str,
        hash: &[u8],
    ) {
        let key = self.key(relative);
        let signature = signature(metadata);
        if !signature.settled(self.started, self.window) {
            self.entries.remove(&key);
            return;
        }
        self.entries.insert(
            key,
            CacheEntry {
                signature,
                salt: salt.to_string(),
                hash: hex::encode(hash),
            },
        );
    }

    /// `relative`'s key: its absolute path under the root.
    fn key(&self, relative: &Path) -> String {
        self.root.join(relative).to_string_lossy().into_owned()
    }

    /// Writes the cache whole to a temporary file, then renames it into place: a run reading
    /// it meanwhile (another job, a concurrent test) sees the old file or the new one, never
    /// half of one. The temporary file goes when anything fails.
    pub(super) fn save(self) -> Result<()> {
        let temporary = self
            .path
            .with_extension(format!("tmp.{}", std::process::id()));
        let cache = CacheFile {
            version: VERSION,
            entries: self.entries,
        };
        let saved = write(&temporary, &cache).and_then(|()| {
            fs::rename(&temporary, &self.path).with_context(|| {
                format!(
                    "Failed to move {} to {}",
                    temporary.display(),
                    self.path.display()
                )
            })
        });
        if saved.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        saved
    }
}

fn write(path: &Path, cache: &CacheFile) -> Result<()> {
    let file = File::create(path)
        .with_context(|| format!("Failed to create cache file {}", path.display()))?;
    let mut writer = BufWriter::new(file);
    serde_json::to_writer(&mut writer, cache)
        .with_context(|| format!("Failed to write cache file {}", path.display()))?;
    writer
        .flush()
        .with_context(|| format!("Failed to write cache file {}", path.display()))
}

/// The entries of the cache file at `path`, or none when it can't be used.
fn read(path: &Path, file: File) -> BTreeMap<String, CacheEntry> {
    match serde_json::from_reader::<_, CacheFile>(BufReader::new(file)) {
        Ok(cache) if cache.version == VERSION => cache.entries,
        Ok(cache) => {
            tracing::debug!(
                "Ignoring hash cache {}: version {}, not {VERSION}",
                path.display(),
                cache.version
            );
            BTreeMap::new()
        }
        Err(error) => {
            tracing::debug!("Ignoring hash cache {}: {error}", path.display());
            BTreeMap::new()
        }
    }
}

/// The file's mtime, and its ctime where the platform has one, in nanoseconds.
fn times(metadata: &fs::Metadata) -> (u128, Option<u128>) {
    let modified = metadata.modified().map_or(0, clock::nanos);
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

mod clock;
#[cfg(test)]
mod tests;
