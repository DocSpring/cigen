//! The search behind `env_files.rs` (#529): a file's text mentions `$GITHUB_PATH`,
//! `$GITHUB_ENV`, `$BASH_ENV` or a workflow command (`::add-path::`), or names a file that does,
//! or runs a task runner whose files do, or a script by a path cigen can't build. The set of
//! files seen bounds the walk, however deep.

use super::bytes::views;
use super::cache::{self, Facts};
use super::own_dirs::own_dirs_replaced;
use crate::inputs::paths::mentions_env_file;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

/// Extensions of scripts a shell or an interpreter runs.
const SCRIPTS: &[&str] = &[
    ".sh", ".bash", ".zsh", ".ksh", ".pl", ".py", ".rb", ".js", ".mjs", ".cjs", ".ts", ".mk",
    ".ps1",
];

/// Whether `text` writes an environment file or prints a workflow command that changes one.
pub(super) fn writes(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    mentions_env_file(text) || lower.contains("::add-path::") || lower.contains("::set-env ")
}

pub(super) struct Scan<'r> {
    pub root: &'r Path,
    seen: BTreeSet<String>,
    /// The directories the step runs in (its start, and each it moves to), where a script it
    /// runs finds its task runner's files and relative names.
    dirs: BTreeSet<String>,
    /// `dirs` joined, for the cache.
    context: String,
    /// Each part of the paths in the project (`cache::names`).
    names: Arc<Option<HashSet<String>>>,
    /// The project's submodules: cigen doesn't read inside one, so a file there may write
    /// anything.
    submodules: Vec<String>,
    /// The directories the files read so far move into (`moves.rs`).
    moved: BTreeSet<String>,
}

impl<'r> Scan<'r> {
    /// A search from a step that runs in `dirs` (the root when empty).
    pub fn new<'d>(root: &'r Path, dirs: impl IntoIterator<Item = &'d str>) -> Self {
        let mut dirs: BTreeSet<String> = dirs.into_iter().map(str::to_string).collect();
        dirs.insert(String::new());
        Self {
            root,
            seen: BTreeSet::new(),
            context: dirs.iter().cloned().collect::<Vec<_>>().join("\n"),
            dirs,
            names: cache::names(root),
            submodules: crate::pathspec::submodule_pins(root)
                .map(|pins| {
                    pins.keys()
                        .map(|path| crate::pathspec::slash(path))
                        .collect()
                })
                .unwrap_or_default(),
            moved: BTreeSet::new(),
        }
    }

    /// Whether `path` is inside a submodule, as written or through a tracked link
    /// (`libs -> vendor/lib`, `libs/setup.sh`).
    fn in_submodule(&self, path: &str) -> bool {
        let inside = |path: &str| {
            (self.submodules.iter()).any(|link| {
                (path.strip_prefix(link.as_str())).is_some_and(|rest| rest.starts_with('/'))
            })
        };
        !self.submodules.is_empty()
            && (inside(path)
                || crate::inputs::real_path(self.root, path).is_some_and(|real| inside(&real)))
    }

    /// Runs `search` until the files it reads move into no directory it doesn't resolve from
    /// yet: each one found joins the step's directories (and the cache's key), and the search
    /// starts again (`cd sub; sh ../tools/b.sh`, where `b.sh`'s `make` reads `sub/Makefile`).
    fn until_settled(&mut self, search: impl Fn(&mut Self) -> bool) -> bool {
        loop {
            if search(self) {
                return true;
            }
            let new: Vec<String> = self.moved.difference(&self.dirs).cloned().collect();
            if new.is_empty() {
                return false;
            }
            self.dirs.extend(new);
            self.context = self.dirs.iter().cloned().collect::<Vec<_>>().join("\n");
            self.seen.clear();
        }
    }

    /// Whether the project file `relative` writes an environment file (`writes`), isn't text,
    /// or reaches one that does.
    pub fn file(&mut self, relative: &str) -> bool {
        self.until_settled(|scan| scan.reached(relative, true))
    }

    /// [`Scan::file`] for a file the step names (`named`) or one reached through another. A
    /// file that isn't UTF-8 counts as a write when named; one a script merely mentions (more
    /// often an image or a fixture, `spec/fixtures/files/a.png`) only when its bytes hold one
    /// of the names.
    fn reached(&mut self, relative: &str, named: bool) -> bool {
        // A documentation file named by a text that can't run text is read for its code alone
        // (`docs.rs`), under a key of its own (`docs::CODE_ONLY`), apart from the file whole.
        if !self.seen.insert(relative.to_string()) {
            return false;
        }
        let facts = self.facts(relative);
        self.moved.extend(facts.dirs.iter().cloned());
        if named && facts.not_utf8 {
            return true;
        }
        if let Some(found) = cache::known(self.root, &self.context, relative) {
            return found;
        }
        let found = facts.writes || facts.next.iter().any(|file| self.reached(file, false));
        if found {
            cache::remember(self.root, &self.context, [&relative.to_string()], true);
        }
        found
    }

    /// What `relative` says itself (read once per snapshot and set of step directories): each
    /// way its bytes read as text (`views`) searched and its names gathered.
    fn facts(&self, relative: &str) -> Arc<Facts> {
        cache::facts(self.root, &self.context, relative, || {
            let (relative, code_only) = relative
                .strip_suffix(docs::CODE_ONLY)
                .map_or((relative, false), |path| (path, true));
            if self.in_submodule(relative) {
                return Facts {
                    writes: true,
                    ..Facts::default()
                };
            }
            let bytes = match crate::tree::read(self.root, Path::new(relative)) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => return Facts::default(),
                Err(_) => {
                    return Facts {
                        writes: true,
                        ..Facts::default()
                    };
                }
            };
            let dir = relative.rsplit_once('/').map_or("", |(dir, _)| dir);
            let not_utf8 = std::str::from_utf8(&bytes).is_err();
            // A binary file: its computed option values are more often bytes that look like one
            // (`-C…$` in a compressed file, #556 round 7). A text file with a NUL (in a comment)
            // or in Latin-1 isn't one.
            let binary = not_utf8 && bytes.contains(&0);
            let npm = relative == "package.json" || relative.ends_with("/package.json");
            let mut views = views(&bytes);
            if code_only {
                views = (views.iter())
                    .map(|text| docs::code(relative, text))
                    .collect();
            }
            let refused = Facts {
                not_utf8,
                writes: true,
                ..Facts::default()
            };
            if views.iter().any(|text| writes(text)) {
                return refused;
            }
            let (mut next, mut dirs) = (BTreeSet::new(), BTreeSet::new());
            for text in &views {
                // Each reading is put in its own directory's terms once, for both searches.
                let text = &own_dirs_replaced(dir, text);
                let Some(files) = self.links(dir, text, true) else {
                    return refused;
                };
                next.extend(docs::marked(text, files));
                // A move to a computed directory: where its files lead isn't known.
                let Some(moved) = self.moves(dir, text, npm, binary) else {
                    return refused;
                };
                dirs.extend(moved);
            }
            Facts {
                not_utf8,
                writes: false,
                next: next.into_iter().collect(),
                dirs: dirs.into_iter().collect(),
            }
        })
    }

    /// Records, when a search from here found no write, that none of the files it went
    /// through reaches one, and returns `found`.
    pub fn finish(&self, found: bool) -> bool {
        if !found {
            cache::remember(self.root, &self.context, &self.seen, false);
        }
        found
    }

    /// Whether `text`, run from `dir`, names a file that writes one, runs a task runner whose
    /// files do, or (when `nested`, a file cigen doesn't read with the shell grammar) runs a
    /// script by a path built from a value cigen can't see (`. "$D/setup.sh"`).
    pub fn text(&mut self, dir: &str, text: &str, nested: bool) -> bool {
        let text = &own_dirs_replaced(dir, text);
        let Some(moves) = self.moves(dir, text, false, false) else {
            return true;
        };
        self.moved.extend(moves);
        self.until_settled(|scan| match scan.links(dir, text, nested) {
            None => true,
            Some(next) => (docs::marked(text, next).iter()).any(|file| scan.reached(file, false)),
        })
    }
}

mod docs;
mod reach;
