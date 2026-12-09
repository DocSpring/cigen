//! What the environment-file search learns about a project file, kept while the files can't
//! change (`crate::pathspec::Snapshot`, #556): each step and each job starts a new
//! [`super::scan::Scan`], and in a large project (mastodon) the same scripts, `package.json`
//! and task files are reached from every one. Outside a snapshot nothing is kept, and a
//! replay's next checkout forgets it all.
//!
//! [`facts`] holds what a file says itself: whether it writes an environment file and which
//! files it leads to. [`known`] holds a finished answer: a file from which a write was found,
//! and every file a search that found none went through (each was followed to its end).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a project file says, before following anything.
#[derive(Default)]
pub(super) struct Facts {
    /// It isn't UTF-8: one a step names directly counts as a write.
    pub not_utf8: bool,
    /// It writes an environment file, or may (unreadable, a script by an unseen directory).
    pub writes: bool,
    /// The project files it names or whose task runner it runs, to follow.
    pub next: Vec<String>,
}

type Key = (PathBuf, String);

#[derive(Default)]
struct Memo {
    facts: HashMap<Key, Arc<Facts>>,
    known: HashMap<Key, bool>,
}

const NAME: &str = "env_files";

fn key(root: &Path, relative: &str) -> Key {
    (root.to_path_buf(), relative.to_string())
}

/// The facts of `relative` under `root`, computed once per snapshot. `compute` reads the tree,
/// so it runs outside the snapshot's memo.
pub(super) fn facts(root: &Path, relative: &str, compute: impl FnOnce() -> Facts) -> Arc<Facts> {
    let kept = crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| {
        memo.facts.get(&key(root, relative)).cloned()
    });
    if let Some(Some(facts)) = kept {
        return facts;
    }
    let facts = Arc::new(compute());
    crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| {
        memo.facts.insert(key(root, relative), facts.clone());
    });
    facts
}

/// Whether a write is reached from `relative`, if a finished search in this snapshot found out.
pub(super) fn known(root: &Path, relative: &str) -> Option<bool> {
    crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| {
        memo.known.get(&key(root, relative)).copied()
    })
    .flatten()
}

/// Records whether a write is reached from each of `files`.
pub(super) fn remember<'a>(root: &Path, files: impl IntoIterator<Item = &'a String>, found: bool) {
    crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| {
        for file in files {
            memo.known.insert(key(root, file), found);
        }
    });
}
