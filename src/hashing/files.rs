//! Hashing files: the per-file digest (with an in-memory and an optional on-disk cache), and
//! listing the files a pattern matches.

use anyhow::{Context, Result, bail};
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
    /// What hashing symlinks has learned about the repository (`links.rs`).
    pub(super) links: super::links::Links,
}

impl FileHasher {
    pub fn new(persistent: Option<HashCache>) -> Self {
        Self {
            cache: BTreeMap::new(),
            persistent,
            links: Default::default(),
        }
    }

    /// Writes the on-disk cache, if there is one.
    pub fn save(self) -> Result<()> {
        match self.persistent {
            Some(cache) => cache.save(),
            None => Ok(()),
        }
    }

    /// The digest of the file at `absolute`, which is `relative` to the project. A symlink is
    /// hashed by where it points and what it points at (`links.rs`), never by following it as
    /// if it were the file.
    pub fn hash_file(&mut self, absolute: &Path, relative: &Path) -> Result<Vec<u8>> {
        if let Some(bytes) = self.cache.get(relative) {
            return Ok(bytes.clone());
        }
        // `git ls-files` lists a submodule as one entry, its gitlink, whether it's checked out,
        // left empty or gone: the submodule is hashed by the commit it's pinned to.
        if let Some(digest) = submodule_digest(&base_of(absolute, relative), relative, absolute)? {
            self.cache.insert(relative.to_path_buf(), digest.clone());
            return Ok(digest);
        }
        let link = fs::symlink_metadata(absolute)
            .with_context(|| format!("Failed to read metadata for {}", absolute.display()))?
            .file_type()
            .is_symlink();
        if link {
            let digest = self.hash_link(&base_of(absolute, relative), absolute)?;
            self.cache.insert(relative.to_path_buf(), digest.clone());
            return Ok(digest);
        }

        let metadata = fs::metadata(absolute)
            .with_context(|| format!("Failed to read metadata for {}", absolute.display()))?;

        if let Some(cache) = &self.persistent
            && let Some(bytes) = cache.lookup(relative, &metadata)?
        {
            self.cache.insert(relative.to_path_buf(), bytes.clone());
            return Ok(bytes);
        }

        let digest = content_digest(absolute)?;
        if let Some(cache) = &mut self.persistent {
            cache.store(relative, &metadata, &digest);
        }
        self.cache.insert(relative.to_path_buf(), digest.clone());
        Ok(digest)
    }
}

/// The SHA-256 of the file at `absolute`, following links.
pub(super) fn content_digest(absolute: &Path) -> Result<Vec<u8>> {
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
    Ok(hasher.finalize().to_vec())
}

/// The digest of the submodule at `relative` (under `base`, at `absolute`), when it's a
/// directory or missing: the commit the index pins it to (`git ls-files -s`, mode 160000), so
/// changing the pin reruns the job and nothing inside it counts. `None` for a file, or for a
/// missing path git doesn't pin (reading it fails as for any file); a directory that isn't a
/// submodule fails, saying so.
pub(super) fn submodule_digest(
    base: &Path,
    relative: &Path,
    absolute: &Path,
) -> Result<Option<Vec<u8>>> {
    // A link (to a directory or not) isn't a gitlink: it hashes as a link.
    let is_dir = match fs::symlink_metadata(absolute) {
        Ok(metadata) if metadata.is_dir() => true,
        Ok(_) => return Ok(None),
        Err(_) => false,
    };
    let path = crate::pathspec::slash(relative);
    let Some(sha) = gitlink_pin(base, &path)? else {
        if is_dir {
            bail!(
                "`{path}` is a directory, not a file or a submodule git knows: an input can name only files"
            );
        }
        return Ok(None);
    };
    let mut hasher = Sha256::new();
    hasher.update(b"gitlink\0");
    hasher.update(sha.as_bytes());
    Ok(Some(hasher.finalize().to_vec()))
}

/// The commit the index pins the submodule at `path` (relative to `base`) to, if it's one.
fn gitlink_pin(base: &Path, path: &str) -> Result<Option<String>> {
    let output = crate::git::command(base)
        .args(["ls-files", "-s", "-z", "--"])
        .arg(format!(":(literal){path}"))
        .output()
        .with_context(|| format!("running git ls-files -s for `{path}`"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(stdout.split('\0').find_map(|entry| {
        let (fields, name) = entry.split_once('\t')?;
        let mut fields = fields.split(' ');
        let (mode, sha) = (fields.next()?, fields.next()?);
        (name == path && mode == "160000").then(|| sha.to_string())
    }))
}

/// The project directory: `absolute` with `relative`'s components taken off its end.
fn base_of(absolute: &Path, relative: &Path) -> PathBuf {
    let mut base = absolute.to_path_buf();
    for _ in relative.components() {
        base.pop();
    }
    base
}

/// File digests kept between runs, keyed by path and checked against size and mtime. A key is
/// the file's absolute path under the checkout's root, not its path relative to it: a cache two
/// checkouts share (a `--cache` outside the checkout, such as `/tmp`) would otherwise give one
/// checkout's digest to a file of the other with the same path, size and mtime, a false skip.
#[derive(Default)]
pub struct HashCache {
    path: PathBuf,
    /// The checkout's root, as `std::fs::canonicalize` gives it.
    root: PathBuf,
    entries: BTreeMap<String, CacheEntry>,
}

#[derive(Serialize, Deserialize)]
struct CacheEntry {
    modified: u64,
    size: u64,
    hash: String,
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
            root,
            entries,
        })
    }

    fn lookup(&self, relative: &Path, metadata: &fs::Metadata) -> Result<Option<Vec<u8>>> {
        let (modified, size) = signature(metadata);
        if let Some(entry) = self.entries.get(&self.key(relative))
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
            self.key(relative),
            CacheEntry {
                modified,
                size,
                hash: hex::encode(hash),
            },
        );
    }

    /// `relative`'s key: its absolute path under the root.
    fn key(&self, relative: &Path) -> String {
        self.root.join(relative).to_string_lossy().into_owned()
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

#[cfg(test)]
mod tests {
    use super::FileHasher;
    use std::path::Path;

    /// cigen hashes a file's bytes as the checkout has them, so CRLF text hashes differently
    /// from LF (#302). A Windows checkout has CRLF, and a `.gitattributes` `eol` change changes
    /// the bytes the build reads: a hash that normalised line endings would miss it, a false
    /// skip.
    #[test]
    fn crlf_and_lf_text_hash_differently() {
        let dir = tempfile::tempdir().unwrap();
        let relative = Path::new("notes.txt");
        let absolute = dir.path().join(relative);
        std::fs::write(&absolute, "one\ntwo\n").unwrap();
        let lf = FileHasher::new(None)
            .hash_file(&absolute, relative)
            .unwrap();
        std::fs::write(&absolute, "one\r\ntwo\r\n").unwrap();
        let crlf = FileHasher::new(None)
            .hash_file(&absolute, relative)
            .unwrap();
        assert_ne!(lf, crlf);
    }
}
