//! [`FileHasher::prepare_objects`]: digesting a pattern's files by git object ID, a few git processes
//! for them all.

use super::{FileHasher, objects};
use anyhow::Result;
use std::fs;
use std::path::{Path, PathBuf};

impl FileHasher {
    /// Digests the regular files among `relatives` (under `base`) by their git object IDs, a
    /// few git processes for them all (`objects.rs`). Links, submodules, directories and files
    /// outside a git work tree are left to [`Self::hash_file`].
    pub(super) fn prepare_objects(&mut self, base: &Path, relatives: &[PathBuf]) -> Result<()> {
        if !self.repositories.contains_key(base) {
            self.repositories
                .insert(base.to_path_buf(), objects::Repository::read(base)?);
        }
        let repository = &self.repositories[base];
        if !repository.git {
            return Ok(());
        }
        // Each file's slashed path, and its metadata when it's on disk.
        let mut wanted: Vec<(PathBuf, String, Option<fs::Metadata>)> = Vec::new();
        for relative in relatives {
            if self.cache.contains_key(relative) {
                continue;
            }
            // A name that isn't UTF-8 can't be passed to git as written: it hashes by its bytes.
            if relative.to_str().is_none() {
                continue;
            }
            let path = crate::pathspec::slash(relative);
            // A file outside the work tree (a link's target may be) hashes by its bytes.
            if repository.top_path(&path).is_none() {
                continue;
            }
            match fs::symlink_metadata(base.join(relative)) {
                Ok(metadata) if metadata.is_file() => {
                    wanted.push((relative.clone(), path, Some(metadata)));
                }
                Ok(_) => {}
                // Left out by a sparse checkout (skip-worktree): the index has it. A file that's
                // simply gone fails, as before, in `hash_file`.
                Err(_) => {
                    if repository
                        .index
                        .get(&path)
                        .is_some_and(|entry| entry.sparse && entry.mode.starts_with("100"))
                    {
                        wanted.push((relative.clone(), path, None));
                    }
                }
            }
        }
        if wanted.is_empty() {
            return Ok(());
        }
        let paths: Vec<String> = wanted.iter().map(|(_, path, _)| path.clone()).collect();
        let attributes = repository.attributes(&paths)?;

        let mut digests: Vec<Option<Vec<u8>>> = vec![None; wanted.len()];
        let mut from_disk = Vec::new();
        for (at, (relative, path, metadata)) in wanted.iter().enumerate() {
            let entry = repository.index.get(path);
            let Some(metadata) = metadata else {
                let entry = entry.expect("a missing file is wanted only when the index has it");
                digests[at] = Some(objects::digest(&entry.mode, &entry.oid, &attributes[at]));
                continue;
            };
            // The index stands for the worktree only after the guard, and never for an entry
            // git is told not to look at.
            if repository.trusted
                && let Some(entry) = entry.filter(|entry| !entry.hidden)
            {
                digests[at] = Some(objects::digest(&entry.mode, &entry.oid, &attributes[at]));
                continue;
            }
            let mode = repository.mode(path, metadata);
            let salt = format!("{mode}\0{}", attributes[at]);
            if let Some(cache) = &self.persistent
                && let Some(bytes) = cache.lookup(relative, metadata, &salt)
            {
                digests[at] = Some(bytes);
                continue;
            }
            from_disk.push((at, mode, salt));
        }
        let disk_paths: Vec<String> = from_disk
            .iter()
            .map(|(at, _, _)| wanted[*at].1.clone())
            .collect();
        let ids = if disk_paths.is_empty() {
            Vec::new()
        } else {
            repository.hash_objects(&disk_paths)?
        };
        for ((at, mode, salt), oid) in from_disk.into_iter().zip(ids) {
            let digest = objects::digest(&mode, &oid, &attributes[at]);
            if let Some(cache) = &mut self.persistent
                && let Some(metadata) = &wanted[at].2
            {
                cache.store(&wanted[at].0, metadata, &salt, &digest);
            }
            digests[at] = Some(digest);
        }
        for ((relative, _, _), digest) in wanted.into_iter().zip(digests) {
            if let Some(digest) = digest {
                self.cache.insert(relative, digest);
            }
        }
        Ok(())
    }
}
