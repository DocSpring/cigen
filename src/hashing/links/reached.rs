//! What a link to a directory reaches: every tracked file under it, and through links inside
//! it, the files under the directories they point at, each directory once.

use super::Target;
use crate::hashing::files::{FileHasher, submodule_digest};
use crate::pathspec::slash;
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

impl FileHasher {
    /// The digest of every tracked file `dir` reaches: the files under it, and through links
    /// inside it, the files under the directories they point at, each directory once.
    pub(super) fn reached(&mut self, dir: &Path) -> Result<Vec<u8>> {
        if let Some(digest) = self.links.reached.get(dir) {
            return Ok(digest.clone());
        }
        let root = self
            .links
            .repo
            .as_ref()
            .expect("target() loaded the repository")
            .root
            .clone();
        let mut visited = BTreeSet::from([dir.to_path_buf()]);
        let mut pending = vec![dir.to_path_buf()];
        let mut files = BTreeMap::new();
        while let Some(next) = pending.pop() {
            for file in self.tracked_under(&next) {
                if files.contains_key(&file) {
                    continue;
                }
                let absolute = root.join(&file);
                let is_link = std::fs::symlink_metadata(&absolute)
                    .map(|metadata| metadata.file_type().is_symlink())
                    .unwrap_or(false);
                let digest = if is_link {
                    if let Target::Directory(target) = self.target(&root, &absolute)?
                        && visited.insert(target.clone())
                    {
                        pending.push(target);
                    }
                    self.link_digest(&root, &absolute)?.finalize().to_vec()
                } else if let Some(digest) = submodule_digest(&root, &file, &absolute)? {
                    // A submodule under the directory counts by its pin, as a listed one does.
                    digest
                } else {
                    self.content(&absolute)?
                };
                files.insert(file, digest);
            }
        }
        let mut hasher = Sha256::new();
        for (file, digest) in &files {
            hasher.update(slash(file).as_bytes());
            hasher.update([0u8]);
            hasher.update(digest);
        }
        let digest = hasher.finalize().to_vec();
        self.links.reached.insert(dir.to_path_buf(), digest.clone());
        Ok(digest)
    }

    /// Tracked files under `dir` (relative to the repository; empty for the root).
    fn tracked_under(&self, dir: &Path) -> Vec<PathBuf> {
        let files = &self.links.repo.as_ref().expect("loaded").files;
        files
            .iter()
            .filter(|file| file.starts_with(dir))
            .cloned()
            .collect()
    }
}
