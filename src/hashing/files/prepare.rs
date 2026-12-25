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
        let relatives: Vec<PathBuf> = relatives
            .iter()
            .filter(|relative| !self.cache.contains_key(*relative))
            .cloned()
            .collect();
        // The links among them a sparse checkout left out, and its left-out `.gitattributes`,
        // in one fetch rather than one each.
        crate::tree::prefetch_links(base, &relatives)?;
        for (relative, digest) in self.object_digests(base, &relatives, true)? {
            self.cache.insert(relative, digest);
        }
        Ok(())
    }

    /// The object-ID digests of the regular files among `relatives` (under `base`), as
    /// [`Self::prepare_objects`] gives them, without keeping them: a file it can't digest this
    /// way (outside git, a link, a submodule, gone) isn't in the answer. `persistent` lets it
    /// use the on-disk cache, which is keyed by the path relative to the project, so only a
    /// caller whose `base` is the project may.
    pub(crate) fn object_digests(
        &mut self,
        base: &Path,
        relatives: &[PathBuf],
        persistent: bool,
    ) -> Result<Vec<(PathBuf, Vec<u8>)>> {
        if !self.repositories.contains_key(base) {
            self.repositories
                .insert(base.to_path_buf(), objects::Repository::read(base)?);
        }
        let repository = &self.repositories[base];
        if !repository.git {
            return Ok(Vec::new());
        }
        // Each file's slashed path, and its metadata when it's on disk.
        let mut wanted: Vec<(PathBuf, String, Option<fs::Metadata>)> = Vec::new();
        for relative in relatives {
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
            return Ok(Vec::new());
        }
        let paths: Vec<String> = wanted.iter().map(|(_, path, _)| path.clone()).collect();
        let attributes = repository.attributes(&paths, self.core.as_deref())?;

        let mut digests: Vec<Option<Vec<u8>>> = vec![None; wanted.len()];
        let mut from_disk = Vec::new();
        for (at, (relative, path, metadata)) in wanted.iter().enumerate() {
            let entry = repository.index.get(path);
            let Some(metadata) = metadata else {
                let entry = entry.expect("a missing file is wanted only when the index has it");
                digests[at] = Some(objects::digest(&entry.mode, &entry.oid, &attributes[at]));
                continue;
            };
            // Hashed for another runner, an untracked file is only what this disk holds: it's
            // left to `hash_file`, which meets it as unreadable (`files::untracked`).
            if self.elsewhere && entry.is_none() {
                continue;
            }
            // The index stands for the worktree only after the guard, and never for an entry
            // git is told not to look at.
            if repository.trusted
                && let Some(entry) = entry.filter(|entry| !entry.hidden)
            {
                digests[at] = Some(objects::digest(&entry.mode, &entry.oid, &attributes[at]));
                continue;
            }
            let mode = repository.mode(path, metadata);
            // The index entry too: the same bytes can stand for another blob once the index
            // changes (a CRLF file committed unconverted, #736).
            let indexed = entry.map_or("", |entry| entry.oid.as_str());
            let salt = format!("{mode}\0{}\0{indexed}", attributes[at]);
            if let Some(cache) = self.persistent.as_ref().filter(|_| persistent)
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
        let mut ids = if disk_paths.is_empty() {
            Vec::new()
        } else {
            repository.hash_objects(&disk_paths)?
        };
        // `hash-object` converts without the index, and can give a CRLF blob's checkout the ID
        // of the LF blob another commit stores (#736). Where its ID isn't the index's, `git
        // diff` decides as `git add` would: a file it finds unchanged takes the index's ID.
        let differs: Vec<usize> = disk_paths
            .iter()
            .zip(&ids)
            .enumerate()
            .filter(|(_, (path, oid))| {
                repository
                    .index
                    .get(*path)
                    .is_some_and(|entry| !entry.hidden && entry.oid != **oid)
            })
            .map(|(at, _)| at)
            .collect();
        if !differs.is_empty() {
            let paths: Vec<String> = differs.iter().map(|at| disk_paths[*at].clone()).collect();
            let changed = repository.changed(&paths)?;
            for at in differs {
                if !changed.contains(&disk_paths[at]) {
                    ids[at] = repository.index[&disk_paths[at]].oid.clone();
                }
            }
        }
        for ((at, mode, salt), oid) in from_disk.into_iter().zip(ids) {
            let digest = objects::digest(&mode, &oid, &attributes[at]);
            if let Some(cache) = self.persistent.as_mut().filter(|_| persistent)
                && let Some(metadata) = &wanted[at].2
            {
                cache.store(&wanted[at].0, metadata, &salt, &digest);
            }
            digests[at] = Some(digest);
        }
        Ok(wanted
            .into_iter()
            .zip(digests)
            .filter_map(|((relative, _, _), digest)| Some((relative, digest?)))
            .collect())
    }
}
