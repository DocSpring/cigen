//! Where a file's text leads the search (`scan.rs`): the directories it moves into and the
//! files it names or runs.

use super::{SCRIPTS, Scan};
use crate::inputs::paths::resolve;
use crate::inputs::steps::env_files::runners::RUNNERS;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

impl Scan<'_> {
    /// The project directories `text` (with its own directories already put as paths,
    /// `own_dirs_replaced`), in a file in `dir`, moves into (`moves.rs`), each resolved from
    /// every directory a name in it is.
    /// `npm`: `text` is a `package.json`'s; `binary`: a binary file's (`moves.rs`). The flag says
    /// a move is to a computed directory: the literal ones are listed all the same.
    pub(super) fn moves(
        &self,
        dir: &str,
        text: &str,
        npm: bool,
        binary: bool,
    ) -> (Vec<String>, bool) {
        let forms: BTreeSet<&str> = self.dirs.iter().map(String::as_str).chain([dir]).collect();
        let (moves, computed) =
            crate::inputs::steps::env_files::moves::all_moves(text, npm, binary);
        let dirs = (moves.iter())
            .flat_map(|word| forms.iter().filter_map(move |from| resolve(from, word)))
            .filter(|path| !path.starts_with('/') && !path.starts_with(".."))
            .filter(|path| crate::tree::is_dir(self.root, Path::new(path)).unwrap_or(true))
            .collect();
        (dirs, computed)
    }

    /// The project files `text` (with its own directories already put as paths), in a file in
    /// `dir`, leads to: those it names from `dir`, from
    /// each directory the step runs in or from the root, and the files of each task runner it
    /// runs in any of those or in a directory it names. A word is looked up only when its last
    /// part is a name in the project's paths (`cache::names`). The second list holds the task
    /// runners' files, apart. The flag says it may write one cigen can't follow (when `nested`,
    /// a script by an unseen directory): the files it names literally are listed all the same,
    /// since a task runner's file may name a writer beside such a script (#683).
    pub(super) fn links(
        &self,
        dir: &str,
        text: &str,
        nested: bool,
    ) -> (Vec<String>, Vec<String>, Vec<String>, bool) {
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
        let computed = nested
            && (words.iter())
                .any(|word| word.contains('$') && SCRIPTS.iter().any(|ext| word.ends_with(ext)));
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
        // A path into a submodule passes too: git lists only the submodule itself, or a tracked
        // link to it. Either is a listed name, so the word's first part must be one; and with no
        // submodules nothing else is looked up (a large binary's words, #556).
        // From a directory in a submodule (`cd vendor/lib && sh setup.sh`) any word may lead
        // inside it.
        let from_submodule =
            (forms.iter()).any(|from| !from.is_empty() && self.in_submodule(&format!("{from}/.")));
        let first_listed = |word: &&&str| {
            let first = word
                .trim_start_matches("./")
                .split('/')
                .next()
                .unwrap_or_default();
            !self.submodules.is_empty()
                && (from_submodule
                    || (self.names.as_ref().as_ref()).is_none_or(|names| names.contains(first)))
        };
        let named: BTreeSet<String> = (words.iter())
            .filter(|word| !word.contains('$'))
            .filter(|word| listed(word) || first_listed(word))
            .flat_map(|word| {
                let listed = listed(&word);
                (forms.iter())
                    .filter_map(move |from| resolve(from, word))
                    .filter(move |path| listed || self.in_submodule(path))
            })
            .filter(|path| !path.starts_with('/') && !path.starts_with(".."))
            .collect();
        let runners: BTreeSet<&str> = (words.iter())
            .map(|word| word.rsplit('/').next().unwrap_or(word))
            .filter(|word| RUNNERS.contains(word))
            .collect();
        let next: Vec<String> = (named.iter())
            .filter(|path| {
                self.in_submodule(path)
                    || crate::tree::is_file(self.root, Path::new(path)).unwrap_or(true)
            })
            .cloned()
            .collect();
        let runs: BTreeSet<String> = (run_words(text).into_iter())
            .flat_map(|word| forms.iter().filter_map(move |from| resolve(from, word)))
            .collect();
        let run: Vec<String> = (next.iter())
            .filter(|path| runs.contains(*path))
            .cloned()
            .collect();
        if runners.is_empty() {
            return (next, run, Vec::new(), computed);
        }
        let mut dirs: BTreeSet<String> = forms.iter().map(|from| from.to_string()).collect();
        dirs.extend(
            named
                .into_iter()
                .filter(|path| crate::tree::is_dir(self.root, Path::new(path)).unwrap_or(false)),
        );
        let mut runner_next = Vec::new();
        for dir in &dirs {
            for runner in &runners {
                runner_next.extend(self.runner_files(dir, runner));
            }
        }
        (next, run, runner_next, computed)
    }
}

/// Programs that run the file they're given as a script.
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "source", "."];

/// Words that only start a command, before the one that names the program.
const PREFIXES: &[&str] = &[
    "!", "if", "then", "else", "elif", "while", "until", "do", "exec", "command", "sudo", "env",
    "nohup", "time",
];

/// The words `text` may run as a script (#780): one where a command stands (`docs/x.md`,
/// `./docs/x.md`), and the first word after a shell or `source` that isn't an option
/// (`sh -e docs/x.md`, `. docs/x.md`). Read loosely, so a word it can't place counts as run:
/// a Markdown file it runs is followed.
fn run_words(text: &str) -> HashSet<&str> {
    let mut run = HashSet::new();
    for command in text.split(|c: char| "\n;&|(){}`".contains(c)) {
        let mut words = (command.split_whitespace())
            .map(|word| word.trim_matches(|c: char| "\"'".contains(c)))
            .filter(|word| !word.is_empty())
            .skip_while(|word| {
                PREFIXES.contains(word) || word.contains('=') && !word.starts_with('-')
            });
        let Some(program) = words.next() else {
            continue;
        };
        run.insert(program);
        if SHELLS.contains(&program.rsplit('/').next().unwrap_or(program))
            && let Some(script) = words.find(|word| !word.starts_with('-'))
        {
            run.insert(script);
        }
    }
    run
}
