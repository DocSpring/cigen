//! The search behind `env_files.rs` (#529): a file's text mentions `$GITHUB_PATH`,
//! `$GITHUB_ENV`, `$BASH_ENV` or a workflow command (`::add-path::`), or names a file that does,
//! or runs a task runner whose files do, or a script by a path cigen can't build. The set of
//! files seen bounds the walk, however deep.

use super::bytes::views;
use super::cache::{self, Facts};
use super::own_dirs::own_dirs_replaced;
use crate::inputs::paths::{mentions_env_file, resolve};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

/// Programs that read files of their own in the directory they run in.
const RUNNERS: &[&str] = &[
    "make", "gmake", "rake", "rails", "just", "task", "npm", "pnpm", "yarn", "bun",
];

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
        }
    }

    /// Whether the project file `relative` writes an environment file (`writes`), isn't text,
    /// or reaches one that does.
    pub fn file(&mut self, relative: &str) -> bool {
        self.reached(relative, true)
    }

    /// [`Scan::file`] for a file the step names (`named`) or one reached through another. A
    /// file that isn't UTF-8 counts as a write when named; one a script merely mentions (more
    /// often an image or a fixture, `spec/fixtures/files/a.png`) only when its bytes hold one
    /// of the names.
    fn reached(&mut self, relative: &str, named: bool) -> bool {
        if !self.seen.insert(relative.to_string()) {
            return false;
        }
        let facts = self.facts(relative);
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
            let views = views(&bytes);
            if views.iter().any(|text| writes(text)) {
                return Facts {
                    not_utf8,
                    writes: true,
                    next: Vec::new(),
                };
            }
            let mut next = BTreeSet::new();
            for text in &views {
                match self.links(dir, text, true) {
                    Some(files) => next.extend(files),
                    None => {
                        return Facts {
                            not_utf8,
                            writes: true,
                            next: Vec::new(),
                        };
                    }
                }
            }
            Facts {
                not_utf8,
                writes: false,
                next: next.into_iter().collect(),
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
        match self.links(dir, text, nested) {
            None => true,
            Some(next) => next.iter().any(|file| self.reached(file, false)),
        }
    }

    /// The project files `text`, in a file in `dir`, leads to: those it names from `dir`, from
    /// each directory the step runs in or from the root, and the files of each task runner it
    /// runs in any of those or in a directory it names. `None` when it may write one cigen
    /// can't follow (when `nested`, a script by an unseen directory). A word is looked up only
    /// when its last part is a name in the project's paths (`cache::names`).
    fn links(&self, dir: &str, text: &str, nested: bool) -> Option<Vec<String>> {
        let text = own_dirs_replaced(dir, text);
        let words: HashSet<&str> = (text.split(|c: char| {
            c.is_whitespace() || "\"'`;&|<>(),[]{}\0\u{feff}\u{fffd}".contains(c)
        }))
        .flat_map(|word| {
            word.split_once('=')
                .map_or(word, |(_, value)| value)
                .split(':')
        })
        .filter(|word| !word.is_empty() && !word.starts_with('-'))
        .collect();
        if nested
            && words
                .iter()
                .any(|word| word.contains('$') && SCRIPTS.iter().any(|ext| word.ends_with(ext)))
        {
            return None;
        }
        let mut forms: BTreeSet<&str> = self.dirs.iter().map(String::as_str).collect();
        forms.insert(dir);
        let listed = |word: &&&str| {
            let last = word
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or_default();
            (self.names.as_ref().as_ref()).is_none_or(|names| names.contains(last))
        };
        let named: BTreeSet<String> = (words.iter())
            .filter(|word| !word.contains('$'))
            .filter(listed)
            .flat_map(|word| forms.iter().map(|from| resolve(from, word)))
            .flatten()
            .filter(|path| !path.starts_with('/') && !path.starts_with(".."))
            .collect();
        let runners: BTreeSet<&str> = (words.iter())
            .map(|word| word.rsplit('/').next().unwrap_or(word))
            .filter(|word| RUNNERS.contains(word))
            .collect();
        let mut next: Vec<String> = (named.iter())
            .filter(|path| crate::tree::is_file(self.root, Path::new(path)).unwrap_or(true))
            .cloned()
            .collect();
        if runners.is_empty() {
            return Some(next);
        }
        let mut dirs: BTreeSet<String> = forms.iter().map(|from| from.to_string()).collect();
        dirs.extend(
            named
                .into_iter()
                .filter(|path| crate::tree::is_dir(self.root, Path::new(path)).unwrap_or(false)),
        );
        for dir in &dirs {
            for runner in &runners {
                next.extend(self.runner_files(dir, runner));
            }
        }
        Some(next)
    }

    /// The files `runner` reads in `dir` without being told.
    fn runner_files(&self, dir: &str, runner: &str) -> Vec<String> {
        let names: &[&str] = match runner {
            "make" | "gmake" => &["Makefile", "makefile", "GNUmakefile"],
            "rake" | "rails" => &["Rakefile", "rakefile", "Rakefile.rb"],
            "just" => &["justfile", "Justfile", ".justfile"],
            "task" => &[
                "Taskfile.yml",
                "Taskfile.yaml",
                "taskfile.yml",
                "taskfile.yaml",
            ],
            _ => &["package.json"],
        };
        let mut files: Vec<String> = names.iter().filter_map(|name| resolve(dir, name)).collect();
        // rake imports `rakelib/*.rake`, and Rails `lib/tasks/**/*.rake`.
        if matches!(runner, "rake" | "rails") {
            for tasks in ["rakelib", "lib/tasks"] {
                let Some(tasks) = resolve(dir, tasks) else {
                    continue;
                };
                let under =
                    crate::tree::files_under(self.root, Path::new(&tasks)).unwrap_or_default();
                files.extend(under.iter().map(|path| crate::pathspec::slash(path)));
            }
        }
        files
    }
}
