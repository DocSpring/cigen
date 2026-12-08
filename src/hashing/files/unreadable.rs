//! Files git can't give (a blob a partial clone couldn't fetch, a link a sparse checkout left
//! out, attributes cigen can't pin down). Hashing them fails with [`crate::tree::Unreadable`],
//! except while a job hasher tolerates them: then each is met as a reason, which the hasher
//! mixes into the job's hash as a value used once, so the job runs and never skips on a guess.
//! A caller that doesn't tolerate them gets the error, so nothing hashes one silently.

use super::FileHasher;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Unreadables {
    /// Each unreadable file and why, so a second look gives the same answer.
    by_path: BTreeMap<PathBuf, String>,
    tolerated: bool,
    met: BTreeSet<String>,
}

/// What an unreadable file digests to while tolerated: never alone, since the job's hash then
/// also holds a value used once.
const UNREADABLE: &[u8] = b"cigen-unreadable\0";

impl FileHasher {
    /// The digest of the file at `absolute`, which is `relative` to the project.
    pub fn hash_file(&mut self, absolute: &Path, relative: &Path) -> Result<Vec<u8>> {
        if let Some(why) = self.unreadable.by_path.get(relative) {
            return self.met(why.clone());
        }
        match self.hash_readable(absolute, relative) {
            Err(error) if crate::tree::is_unreadable(&error) => {
                let why = format!("{error:#}");
                self.unreadable
                    .by_path
                    .insert(relative.to_path_buf(), why.clone());
                self.met(why)
            }
            digest => digest,
        }
    }

    /// Digests the regular files among `relatives` (under `base`) by their git object IDs, a
    /// few git processes for them all (`prepare.rs`). Links, submodules, directories and files
    /// outside a git work tree are left to [`Self::hash_file`]. While unreadable files are
    /// tolerated, one that fails the batch is left to [`Self::hash_file`] too.
    pub fn prepare(&mut self, base: &Path, relatives: &[PathBuf]) -> Result<()> {
        match self.prepare_objects(base, relatives) {
            Err(error) if self.unreadable.tolerated && crate::tree::is_unreadable(&error) => Ok(()),
            prepared => prepared,
        }
    }

    /// From now until [`Self::stop_tolerating`], an unreadable file digests to a placeholder
    /// and its reason is kept. Returns whether they were already tolerated.
    pub fn tolerate_unreadable(&mut self) -> bool {
        std::mem::replace(&mut self.unreadable.tolerated, true)
    }

    /// Whether unreadable files are tolerated now.
    pub fn tolerates_unreadable(&self) -> bool {
        self.unreadable.tolerated
    }

    /// Goes back to `before` (from [`Self::tolerate_unreadable`]) and returns the reasons met
    /// since, each once: the caller must make its hash a value used once if there are any.
    pub fn stop_tolerating(&mut self, before: bool) -> Vec<String> {
        self.unreadable.tolerated = before;
        std::mem::take(&mut self.unreadable.met)
            .into_iter()
            .collect()
    }

    fn met(&mut self, why: String) -> Result<Vec<u8>> {
        if !self.unreadable.tolerated {
            return Err(crate::tree::Unreadable::message(why).into());
        }
        self.unreadable.met.insert(why);
        Ok(UNREADABLE.to_vec())
    }
}

/// The error for a file `hash_file` can't find on disk: a link a sparse checkout left out is
/// unreadable (its target may be left out too, and cigen follows links only on disk); anything
/// else is simply gone.
pub(super) fn off_disk(
    base: &Path,
    relative: &Path,
    absolute: &Path,
    error: std::io::Error,
) -> anyhow::Error {
    if crate::tree::is_link(base, relative).unwrap_or(false) {
        return crate::tree::Unreadable::message(format!(
            "`{}` is a symbolic link the sparse checkout left out, so cigen can't hash it: add it \
             and what it points at to the sparse set (`git sparse-checkout add`)",
            crate::pathspec::slash(relative)
        ))
        .into();
    }
    anyhow::Error::new(error).context(format!(
        "Failed to read metadata for {}",
        absolute.display()
    ))
}
