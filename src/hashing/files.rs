//! Hashing files: the per-file digest (with an in-memory and an optional on-disk cache), and
//! listing the files a pattern matches.

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};

mod cache;
mod objects;
mod prepare;
mod unreadable;
pub use cache::HashCache;
pub use objects::HOSTED_WINDOWS_CHECKOUT;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

/// Digests files by path relative to the project, each file read at most once.
pub struct FileHasher {
    cache: BTreeMap<PathBuf, Vec<u8>>,
    persistent: Option<HashCache>,
    /// What hashing symlinks has learned about the repository (`links.rs`).
    pub(super) links: super::links::Links,
    /// What hashing by object ID needs from each project directory, read once (`objects.rs`).
    repositories: BTreeMap<PathBuf, objects::Repository>,
    /// Files git can't give, and what a job hasher has met of them (`unreadable.rs`).
    unreadable: unreadable::Unreadables,
    /// The core settings hashed in place of the repository's, for a checkout made elsewhere
    /// ([`Self::for_hosted_windows`]); `None` hashes this checkout's own.
    core: Option<String>,
    /// The hash stands for a job that runs on another runner (the planner's, STATUS known
    /// problem 72): a file git doesn't track is only what this runner's disk holds, so it
    /// hashes as a value used once ([`Self::for_another_runner`]).
    elsewhere: bool,
}

impl FileHasher {
    pub fn new(persistent: Option<HashCache>) -> Self {
        Self {
            cache: BTreeMap::new(),
            persistent,
            links: Default::default(),
            repositories: BTreeMap::new(),
            unreadable: Default::default(),
            core: None,
            elsewhere: false,
        }
    }

    /// This hasher, for jobs that run on another runner than the one hashing them (the
    /// planner's): a file git doesn't track, which another runner's disk may hold differently
    /// or not at all, hashes as a value used once, so the job runs and hashes it itself.
    pub fn for_another_runner(mut self) -> Self {
        self.elsewhere = true;
        self
    }

    /// A hasher for a job on a GitHub-hosted Windows runner, hashed elsewhere (the planner, on
    /// Linux): each file's digest holds that runner's checkout settings
    /// ([`objects::HOSTED_WINDOWS_CHECKOUT`]) in place of this repository's, so it's the
    /// digest the job's own run gives. Its digests stay its own: no other hasher shares them.
    pub fn for_hosted_windows() -> Self {
        Self {
            core: Some(objects::hosted_windows_core()),
            ..Self::new(None)
        }
    }

    /// Writes the on-disk cache, if there is one.
    pub fn save(self) -> Result<()> {
        match self.persistent {
            Some(cache) => cache.save(),
            None => Ok(()),
        }
    }

    /// [`Self::hash_file`] for a file git can give: a symlink is hashed by where it points and
    /// what it points at (`links.rs`), never by following it as if it were the file.
    fn hash_readable(&mut self, absolute: &Path, relative: &Path) -> Result<Vec<u8>> {
        if let Some(bytes) = self.cache.get(relative) {
            return Ok(bytes.clone());
        }
        let base = base_of(absolute, relative);
        self.prepare_objects(&base, std::slice::from_ref(&relative.to_path_buf()))?;
        if let Some(bytes) = self.cache.get(relative) {
            return Ok(bytes.clone());
        }
        // `git ls-files` lists a submodule as one entry, its gitlink, whether it's checked out,
        // left empty or gone: the submodule is hashed by the commit it's pinned to.
        if let Some(digest) = submodule_digest(&base_of(absolute, relative), relative, absolute)? {
            self.cache.insert(relative.to_path_buf(), digest.clone());
            return Ok(digest);
        }
        let link = match fs::symlink_metadata(absolute) {
            Ok(metadata) => metadata.file_type().is_symlink(),
            // A link a sparse checkout left out is hashed from git, as it is on disk.
            Err(_) if crate::tree::is_link(&base, relative)? => true,
            Err(error) => return Err(unreadable::off_disk(absolute, error)),
        };
        if link {
            let digest = self.hash_link(&base_of(absolute, relative), absolute)?;
            self.cache.insert(relative.to_path_buf(), digest.clone());
            return Ok(digest);
        }

        let metadata = fs::metadata(absolute)
            .with_context(|| format!("Failed to read metadata for {}", absolute.display()))?;

        // Hashed for another runner: a file git doesn't track, whatever its name, is only what
        // this disk holds (STATUS known problem 72).
        if self.elsewhere && untracked(&base, relative)? {
            return Err(crate::tree::Unreadable::message(format!(
                "`{}`{UNTRACKED_ELSEWHERE}",
                relative.display()
            ))
            .into());
        }

        // Outside a git work tree: the file's bytes.
        if let Some(cache) = &self.persistent
            && let Some(bytes) = cache.lookup(relative, &metadata, CONTENT)
        {
            self.cache.insert(relative.to_path_buf(), bytes.clone());
            return Ok(bytes);
        }
        let mut hasher = Sha256::new();
        hasher.update(CONTENT.as_bytes());
        hasher.update(content_digest(absolute)?);
        let digest = hasher.finalize().to_vec();
        if let Some(cache) = &mut self.persistent {
            cache.store(relative, &metadata, CONTENT, &digest);
        }
        self.cache.insert(relative.to_path_buf(), digest.clone());
        Ok(digest)
    }
}

/// What the reason for a file [`FileHasher::for_another_runner`] can't hash ends with.
const UNTRACKED_ELSEWHERE: &str = ", a file git doesn't track, is only what this runner's disk \
                                   holds: the job's runner may hold another copy, or none";

/// Whether a job hash's values used once (`JobHash::used_once`) hold a file git doesn't track,
/// met hashing for another runner: the planner then leaves the job to hash it itself.
pub fn reads_untracked_elsewhere(used_once: &[String]) -> bool {
    used_once
        .iter()
        .any(|why| why.contains(UNTRACKED_ELSEWHERE))
}

/// Whether `relative` (under `base`) is in a git work tree that doesn't track it. Asked of git
/// by the path's bytes, so a name that isn't UTF-8 is answered too; outside a work tree (git
/// fails), it isn't.
fn untracked(base: &Path, relative: &Path) -> Result<bool> {
    let mut pathspec = std::ffi::OsString::from(":(literal)");
    pathspec.push(relative.as_os_str());
    let output = crate::git::command(base)
        .arg("ls-files")
        .arg("-z")
        .arg("--")
        .arg(pathspec)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .context("running git ls-files")?;
    Ok(output.status.success() && output.stdout.is_empty())
}

/// What a file outside a git work tree is hashed under: its bytes, not a git object.
const CONTENT: &str = "bytes\0";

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

    /// A file git doesn't track, hashed for another runner (the planner's), is unreadable: the
    /// job's hash is used once. That holds for a name that isn't UTF-8, which git is asked
    /// about by its bytes; a tracked one hashes as before (STATUS known problem 72).
    #[cfg(unix)]
    #[test]
    fn an_untracked_name_that_isnt_utf8_is_unreadable_for_another_runner() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let status = crate::git::command(dir.path())
                .args(args)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?}");
        };
        git(&["init", "--quiet"]);
        let name = std::ffi::OsStr::from_bytes(b"calf\xe9.sh");
        let relative = Path::new(name);
        let absolute = dir.path().join(relative);
        // A filesystem that refuses such a name (APFS) can't hold the case.
        if std::fs::write(&absolute, "echo cached\n").is_err() {
            return;
        }
        let met = |hasher: &mut FileHasher| {
            let before = hasher.tolerate_unreadable();
            hasher.hash_file(&absolute, relative).unwrap();
            hasher.stop_tolerating(before)
        };
        assert!(met(&mut FileHasher::new(None)).is_empty());
        let reasons = met(&mut FileHasher::new(None).for_another_runner());
        assert!(
            reasons.iter().any(|why| why.contains("doesn't track")),
            "{reasons:?}"
        );
        // Tracked, it hashes by its content for the planner too.
        git(&["-c", "core.quotepath=false", "add", "--", "."]);
        assert!(met(&mut FileHasher::new(None).for_another_runner()).is_empty());
    }
}
