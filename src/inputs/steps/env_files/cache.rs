//! What the environment-file search learns about a project file, kept while the files can't
//! change (`crate::pathspec::Snapshot`, #556): each step and each job starts a new
//! [`super::scan::Scan`], and in a large project (mastodon) the same scripts, `package.json`
//! and task files are reached from every one. Outside a snapshot nothing is kept, and a
//! replay's next checkout forgets it all.
//!
//! [`facts`] holds what a file says itself: whether it writes an environment file and which
//! files it leads to. [`known`] holds a finished answer: a file from which a write was found,
//! and every file a search that found none went through (each was followed to its end). Both
//! depend on the directories the step runs in (`cd sub && sh ../tools/a.sh`, where `a.sh`'s
//! `make` reads `sub/Makefile`), so they're held per set of them. [`names`] holds every name
//! in the project's paths, the gate a word passes before cigen looks for its file.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a project file says, before following anything.
#[derive(Default)]
pub(super) struct Facts {
    /// It isn't UTF-8: one a step names directly counts as a write.
    pub not_utf8: bool,
    /// It writes an environment file, or may (unreadable, or in a submodule).
    pub writes: bool,
    /// cigen couldn't read it, or it's in a submodule: `writes` for what it can't see, which the
    /// error says (#658).
    pub unread: bool,
    /// It runs a script by a path, or moves into a directory, built from a value cigen can't
    /// see: a write in a file it names. Read through a task runner's files, that doesn't count
    /// (`scan.rs`).
    pub computed: bool,
    /// Why it may reach a file the search can't name, through a task runner's files or not
    /// (`scan/unseen.rs`, #570): a write in a file it reaches.
    pub unseen: Option<&'static str>,
    /// The project files it names, to follow.
    pub next: Vec<String>,
    /// The files in `next` it only mentions (`scan/mentions.rs`): a Markdown file it doesn't
    /// run (#780), or a file a `package.json` names only as data (#793). Each is searched by its
    /// own text, without following its names.
    pub mentioned: Vec<String>,
    /// The files of the task runners it runs (`runners.rs`), to follow as a task runner's.
    pub runner_next: Vec<String>,
    /// The project directories it moves into (`moves.rs`), which the search then resolves from.
    pub dirs: Vec<String>,
}

/// The project's root, the step's directories (joined by newlines) and the file.
type Key = (PathBuf, String, String);

#[derive(Default)]
struct Memo {
    facts: HashMap<Key, Arc<Facts>>,
    known: HashMap<Key, bool>,
    names: HashMap<PathBuf, Arc<Option<HashSet<String>>>>,
    lowered: HashMap<PathBuf, Arc<HashMap<String, Vec<String>>>>,
}

const NAME: &str = "env_files";

fn key(root: &Path, dirs: &str, relative: &str) -> Key {
    (root.to_path_buf(), dirs.to_string(), relative.to_string())
}

/// Each part of every path git lists in the project (tracked, or untracked and not ignored:
/// `tools`, `a.sh` for `tools/a.sh`), once per snapshot: a word names a file or directory only
/// if its last part is one. Each part is there in lower case too, for a runner whose file
/// system ignores case (#570, [`case_matches`]). `None` when git can't list them, so that every
/// word is looked up.
pub(super) fn names(root: &Path) -> Arc<Option<HashSet<String>>> {
    let kept =
        crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| memo.names.get(root).cloned());
    if let Some(Some(names)) = kept {
        return names;
    }
    let listed = crate::tree::files_under(root, Path::new(""))
        .ok()
        .map(|paths| {
            (paths.iter())
                .flat_map(|path| path.components())
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .flat_map(|part| [part.to_lowercase(), part])
                .collect()
        });
    let names = Arc::new(listed);
    crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| {
        memo.names.insert(root.to_path_buf(), names.clone());
    });
    names
}

/// Every path git lists, by its lower case (`tools/b.sh` for `tools/B.sh`), once per snapshot:
/// on a macOS or Windows runner a name runs each path that matches it in any case (#570), and
/// cigen can't tell the runner's file system.
pub(super) fn lowered(root: &Path) -> Arc<HashMap<String, Vec<String>>> {
    let kept =
        crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| memo.lowered.get(root).cloned());
    if let Some(Some(lowered)) = kept {
        return lowered;
    }
    let mut lowered: HashMap<String, Vec<String>> = HashMap::new();
    for listed in crate::tree::files_under(root, Path::new("")).unwrap_or_default() {
        let listed = crate::pathspec::slash(&listed);
        lowered
            .entry(listed.to_lowercase())
            .or_default()
            .push(listed);
    }
    let lowered = Arc::new(lowered);
    crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| {
        memo.lowered.insert(root.to_path_buf(), lowered.clone());
    });
    lowered
}

/// The facts of `relative` under `root`, computed once per snapshot. `compute` reads the tree,
/// so it runs outside the snapshot's memo.
pub(super) fn facts(
    root: &Path,
    dirs: &str,
    relative: &str,
    compute: impl FnOnce() -> Facts,
) -> Arc<Facts> {
    let kept = crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| {
        memo.facts.get(&key(root, dirs, relative)).cloned()
    });
    if let Some(Some(facts)) = kept {
        return facts;
    }
    let facts = Arc::new(compute());
    crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| {
        memo.facts.insert(key(root, dirs, relative), facts.clone());
    });
    facts
}

/// Whether a write is reached from `relative`, if a finished search in this snapshot found out.
pub(super) fn known(root: &Path, dirs: &str, relative: &str) -> Option<bool> {
    crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| {
        memo.known.get(&key(root, dirs, relative)).copied()
    })
    .flatten()
}

/// Records whether a write is reached from each of `files`.
pub(super) fn remember<'a>(
    root: &Path,
    dirs: &str,
    files: impl IntoIterator<Item = &'a String>,
    found: bool,
) {
    crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| {
        for file in files {
            memo.known.insert(key(root, dirs, file), found);
        }
    });
}
