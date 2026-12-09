//! The search behind `env_files.rs` (#529): a file's text mentions `$GITHUB_PATH`,
//! `$GITHUB_ENV`, `$BASH_ENV` or a workflow command (`::add-path::`), or names a file that does,
//! or runs a task runner whose files do, or a script by a path cigen can't build. The set of
//! files seen bounds the walk, however deep.

use super::bytes::{binary_writes, decoded};
use super::cache::{self, Facts};
use crate::inputs::paths::{mentions_env_file, resolve};
use std::collections::BTreeSet;
use std::path::Path;

/// Programs that read files of their own in the directory they run in.
const RUNNERS: &[&str] = &[
    "make", "gmake", "rake", "rails", "just", "task", "npm", "pnpm", "yarn", "bun",
];

/// Extensions of scripts a shell or an interpreter runs.
const SCRIPTS: &[&str] = &[
    ".sh", ".bash", ".zsh", ".ksh", ".pl", ".py", ".rb", ".js", ".mjs", ".cjs", ".ts", ".mk",
    ".ps1",
];

/// Spellings of a script's or an action's own directory, and of the workspace.
const OWN_DIR: &[&str] = &[
    "$(cd \"$(dirname \"$0\")\" && pwd)",
    "$(cd \"$(dirname \"${BASH_SOURCE[0]}\")\" && pwd)",
    "$(dirname \"${BASH_SOURCE[0]}\")",
    "$(dirname \"$BASH_SOURCE\")",
    "$(dirname \"$0\")",
    "$(dirname $0)",
    "${BASH_SOURCE%/*}",
    "${0%/*}",
    "${GITHUB_ACTION_PATH}",
    "$GITHUB_ACTION_PATH",
    "${{ github.action_path }}",
    "${{github.action_path}}",
];
const WORKSPACE: &[&str] = &[
    "${GITHUB_WORKSPACE}",
    "$GITHUB_WORKSPACE",
    "${{ github.workspace }}",
    "${{github.workspace}}",
];

/// Whether `text` writes an environment file or prints a workflow command that changes one.
pub(super) fn writes(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    mentions_env_file(text) || lower.contains("::add-path::") || lower.contains("::set-env ")
}

pub(super) struct Scan<'r> {
    pub root: &'r Path,
    pub seen: BTreeSet<String>,
}

impl Scan<'_> {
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
        if let Some(found) = cache::known(self.root, relative) {
            return found;
        }
        let found = facts.writes || facts.next.iter().any(|file| self.reached(file, false));
        if found {
            cache::remember(self.root, [&relative.to_string()], true);
        }
        found
    }

    /// What `relative` says itself (read once per run): a Latin-1 or UTF-16 script decoded,
    /// searched and its names gathered; a binary (a compiled helper, a `.pyc`) only searched
    /// for the names (`binary_writes`), never followed.
    fn facts(&self, relative: &str) -> std::sync::Arc<Facts> {
        cache::facts(self.root, relative, || {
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
            let (writes, next) = match decoded(&bytes) {
                Some(text) if writes(&text) => (true, Vec::new()),
                Some(text) => match self.links(dir, &text, true) {
                    Some(next) => (false, next),
                    None => (true, Vec::new()),
                },
                None => (binary_writes(&bytes), Vec::new()),
            };
            Facts {
                not_utf8,
                writes,
                next,
            }
        })
    }

    /// Records, when a search from here found no write, that none of the files it went
    /// through reaches one, and returns `found`.
    pub fn finish(&self, found: bool) -> bool {
        if !found {
            cache::remember(self.root, &self.seen, false);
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

    /// The project files `text`, run from `dir`, leads to: those it names, and the files of each
    /// task runner it runs, here, at the root and in each directory it names. `None` when it
    /// may write one cigen can't follow (when `nested`, a script by an unseen directory).
    fn links(&self, dir: &str, text: &str, nested: bool) -> Option<Vec<String>> {
        let text = own_dirs_replaced(dir, text);
        let words: Vec<&str> = (text
            .split(|c: char| c.is_whitespace() || "\"'`;&|<>(),[]{}".contains(c)))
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
        let named: BTreeSet<String> = (words.iter())
            .filter(|word| !word.contains('$'))
            .flat_map(|word| [resolve(dir, word), resolve("", word)])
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
        let mut dirs = BTreeSet::from([dir.to_string(), String::new()]);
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

/// `text` with each spelling of the script's own directory (`$(dirname "$0")`, an action's
/// `$GITHUB_ACTION_PATH`) and of the workspace put as a path, and each variable set to one of
/// them (`D="$(dirname "$0")"`) too.
fn own_dirs_replaced(dir: &str, text: &str) -> String {
    let own = if dir.is_empty() { "." } else { dir };
    let mut text = text.to_string();
    for spelling in OWN_DIR {
        text = text.replace(spelling, own);
    }
    for spelling in WORKSPACE {
        text = text.replace(spelling, ".");
    }
    let assigned: Vec<String> = (text.lines())
        .filter_map(|line| {
            let line = line
                .trim()
                .trim_start_matches("export ")
                .trim_start_matches("local ");
            let (name, value) = line.split_once('=')?;
            let value = value.trim().trim_matches('"');
            let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            (plain && !name.is_empty() && (value == own || value == ".")).then(|| name.to_string())
        })
        .collect();
    for name in assigned {
        let path = if text.contains(&format!("{name}={own}"))
            || text.contains(&format!("{name}=\"{own}\""))
        {
            own
        } else {
            "."
        };
        text = text
            .replace(&format!("${{{name}}}"), path)
            .replace(&format!("${name}"), path);
    }
    text
}
