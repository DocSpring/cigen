//! Hashing a tracked symlink. git tracks a link's text (where it points), not what it points at,
//! but a job reads what it points at, so the digest covers both:
//!
//! - the link's text, as `read_link` gives it, so re-pointing a link changes the hash;
//! - what it resolves to inside the project: a file's content, or for a directory every
//!   tracked file under it. A link to a file outside the job's inputs still reruns the job when
//!   that file changes;
//! - for a link that leaves the project, or doesn't resolve (dangling, or a loop), a marker for
//!   that case. Its target can't be hashed, so only its text counts.
//!
//! Hashing never fails on a link and never drops one. A link that leads back to a directory
//! being hashed (`a/up -> ..`) hashes as a cycle marker there, so it terminates.
use super::files::FileHasher;
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// What a link resolved to, as hashed.
enum Target {
    File(Vec<u8>),
    /// A directory's tracked files, with their digests.
    Directory(Vec<(PathBuf, Vec<u8>)>),
    /// It resolves outside the project.
    Outside,
    /// It doesn't resolve: dangling, or a loop of links.
    Unresolved,
}

impl FileHasher {
    /// The digest of the link at `absolute`, in the project at `base`.
    pub(super) fn hash_link(&mut self, base: &Path, absolute: &Path) -> Result<Vec<u8>> {
        // A link that can't be read is still a link: hash it as unresolved rather than fail.
        let text = std::fs::read_link(absolute)
            .map(|text| text.to_string_lossy().into_owned())
            .unwrap_or_default();
        let target = self.target(base, absolute)?;
        let mut hasher = Sha256::new();
        // A prefix no regular file's digest input can share with a link's.
        hasher.update(b"cigen-symlink\0");
        hasher.update(text.as_bytes());
        hasher.update([0u8]);
        match target {
            Target::File(digest) => {
                hasher.update(b"file\0");
                hasher.update(&digest);
            }
            Target::Directory(files) => {
                hasher.update(b"directory\0");
                for (path, digest) in files {
                    hasher.update(path.to_string_lossy().as_bytes());
                    hasher.update([0u8]);
                    hasher.update(&digest);
                }
            }
            Target::Outside => hasher.update(b"outside\0"),
            Target::Unresolved => hasher.update(b"unresolved\0"),
        }
        Ok(hasher.finalize().to_vec())
    }

    fn target(&mut self, base: &Path, absolute: &Path) -> Result<Target> {
        let Ok(resolved) = std::fs::canonicalize(absolute) else {
            return Ok(Target::Unresolved);
        };
        let Ok(root) = std::fs::canonicalize(base) else {
            return Ok(Target::Unresolved);
        };
        let Ok(inside) = resolved.strip_prefix(&root) else {
            return Ok(Target::Outside);
        };
        let inside = inside.to_path_buf();
        if resolved.is_dir() {
            let mut files = Vec::new();
            for file in crate::pathspec::files_under(base, &inside)? {
                let digest = self.hash_file(&base.join(&file), &file)?;
                files.push((file, digest));
            }
            Ok(Target::Directory(files))
        } else {
            Ok(Target::File(self.hash_file(&resolved, &inside)?))
        }
    }
}
