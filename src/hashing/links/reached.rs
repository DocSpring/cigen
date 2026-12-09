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
        // First every file the directory reaches, following directory links, and the files
        // that file links lead to; then their contents in one batch (`digest_together`), a few
        // git processes however many directories the links join; then each file's digest.
        let mut visited = BTreeSet::from([dir.to_path_buf()]);
        let mut pending = vec![dir.to_path_buf()];
        let mut reached: BTreeMap<PathBuf, bool> = BTreeMap::new();
        let mut contents = Vec::new();
        // A wave at a time: the directories the last wave's links led to, with the blobs of the
        // links a sparse checkout left out under them all fetched together.
        while !pending.is_empty() {
            let mut wave = Vec::new();
            for next in std::mem::take(&mut pending) {
                wave.extend(
                    self.tracked_under(&next)
                        .into_iter()
                        .filter(|file| !reached.contains_key(file)),
                );
            }
            crate::tree::prefetch_links(&root, &wave)?;
            for file in wave {
                if reached.contains_key(&file) {
                    continue;
                }
                // On disk, or a link a sparse checkout left out.
                let is_link = crate::tree::is_link(&root, &file)?;
                if is_link {
                    match self.resolve(&root, &root.join(&file))?.0 {
                        Target::Directory(target) if visited.insert(target.clone()) => {
                            pending.push(target);
                        }
                        Target::File(target) => contents.push(target),
                        _ => {}
                    }
                } else {
                    contents.push(file.clone());
                }
                reached.insert(file, is_link);
            }
        }
        self.digest_together(&root, &contents)?;
        let mut files = BTreeMap::new();
        for (file, is_link) in reached {
            let absolute = root.join(&file);
            let digest = if is_link {
                self.link_digest(&root, &absolute)?.0.finalize().to_vec()
            } else if let Some(digest) = submodule_digest(&root, &file, &absolute)? {
                // A submodule under the directory counts by its pin, as a listed one does.
                digest
            } else {
                self.content(&absolute)?
            };
            files.insert(file, digest);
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

    /// Digests the regular files among `files` (relative to the repository at `root`) by object
    /// ID in one batch, a few git processes for them all, and keeps each for [`Self::content`].
    fn digest_together(&mut self, root: &Path, files: &[PathBuf]) -> Result<()> {
        let wanted: Vec<PathBuf> = files
            .iter()
            .filter(|file| !self.links.content.contains_key(&root.join(file)))
            .cloned()
            .collect();
        for (file, digest) in self.object_digests(root, &wanted, false)? {
            self.links.content.insert(root.join(file), digest);
        }
        Ok(())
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
