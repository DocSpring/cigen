//! Reading the project's files the way CI's checkout has them: a file git ignores is never
//! there, a tracked file is, and its content comes from disk. An untracked file git doesn't
//! ignore counts as the disk has it (one about to be committed, or a project before its first
//! commit). Planning asks "which file is
//! there" (a lockfile, a version file, a script a step names) and reads its text; an untracked
//! or ignored file of the same name (a local `Cargo.lock`, a contributor's `.node-version`, build
//! output) must change neither the answer nor the hash, since CI's clean checkout never has it.
//!
//! Every read of a project file in `src/inputs` and `src/modules` goes through here
//! (`tests/tree_reads_only.rs` fails any other). Outside a git repository, or for a path outside
//! its work tree, the disk answers, as before.
//!
//! A tracked file a sparse checkout left off the disk (skip-worktree) is read from git: the index
//! names its blob, and a partial clone fetches a blob it lacks (`blobs`, `fetch`). One that can't
//! be read that way is an [`Unreadable`] error, never "not there": a missing manifest would
//! silently change the derived inputs, and hashing makes the hash a value used once instead.

use anyhow::Result;
use std::path::Path;

mod blobs;
mod entry;
mod fetch;
mod index;
mod links;
mod listed;
mod objects;
mod prefetch;
mod reads;
mod through;
mod under;

use entry::{read_entry, submodule};
pub use links::links_under;
pub use prefetch::{prefetch, prefetch_links};
pub use reads::{
    exists, is_dir, is_executable, is_file, is_link, left_out_attributes, link_text, need_blobs,
    read, read_at_most, read_file, read_to_string,
};
pub use under::files_under;

pub use blobs::{MAX_LINKS, Unreadable, is_unreadable};
pub use fetch::TOKEN_VAR;
pub use listed::{Listing, files_matching, repository_top};

/// What git tracks at a path, relative to the directory it was asked from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A tracked file (or symlink, or gitlink). `skip_worktree` when git is told it's absent
    /// from the disk on purpose, as a sparse checkout does.
    File { skip_worktree: bool },
    /// Git tracks files under it.
    Dir,
    /// Git tracks nothing at or under it, but there's an untracked file there that git doesn't
    /// ignore (one about to be committed, or a project before its first commit): the disk
    /// answers.
    Untracked,
    /// Git tracks nothing at or under it, and ignores anything the disk has there (a local
    /// `Cargo.lock`, build output): never there, as in CI's checkout.
    Ignored,
    /// Not git's to answer: no repository, or a path outside its work tree. The disk decides.
    Disk,
}

/// What git tracks at `rel` (relative to `base`, or absolute), remembered inside a
/// [`crate::pathspec::Snapshot`]. The repository `base` is in answers, so a nested `.git` it
/// doesn't know about (a stray `git init`, an upstream cloned over a vendored copy) never answers
/// for files it tracks; a submodule's index answers for the files inside it.
pub fn entry(base: &Path, rel: &Path) -> Result<Entry> {
    if let Some((submodule, inside)) = submodule(base, rel)? {
        return entry(&submodule, &inside);
    }
    if crate::pathspec::snapshot_active() {
        return listed::entry(base, rel);
    }
    read_entry(base, rel)
}

/// `std::fs::canonicalize`, remembered inside a [`crate::pathspec::Snapshot`], while the files
/// can't change: every path question resolves the same few directories again (#950).
pub(crate) fn canonical(path: &Path) -> std::io::Result<std::path::PathBuf> {
    type Memo = std::collections::HashMap<std::path::PathBuf, Option<std::path::PathBuf>>;
    const NAME: &str = "tree::canonical";
    let known = crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| memo.get(path).cloned());
    if let Some(Some(known)) = known {
        return known.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("`{}` doesn't resolve", path.display()),
            )
        });
    }
    // tree: a path with its links resolved
    let found = std::fs::canonicalize(path);
    crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| {
        memo.insert(path.to_path_buf(), found.as_ref().ok().cloned())
    });
    found
}
