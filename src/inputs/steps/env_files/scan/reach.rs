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
    /// since a task runner's file may name a writer beside such a script (#683). `file` is the
    /// text's path (`None`: the step's own text), which says how its comment lines look (#816).
    pub(super) fn links(
        &self,
        dir: &str,
        text: &str,
        nested: bool,
        code: bool,
        file: Option<&str>,
    ) -> (Vec<String>, Vec<String>, Vec<String>, bool) {
        let words: HashSet<&str> = words_of(text).chain(quoted_with_space(text)).collect();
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
            (self.names.as_ref().as_ref())
                .is_none_or(|names| names.contains(last) || names.contains(&last.to_lowercase()))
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
        // A name in another letter case leads to each file it may be on a runner whose file
        // system ignores case (#570).
        let next: Vec<String> = (named.iter())
            .flat_map(|path| {
                let exact = self.in_submodule(path)
                    || crate::tree::is_file(self.root, Path::new(path)).unwrap_or(true);
                // git can track both `B.sh` and `b.sh`, and a macOS checkout holds one of them.
                let others = self.case_matches(path);
                exact.then(|| path.clone()).into_iter().chain(others)
            })
            .collect::<BTreeSet<String>>()
            .into_iter()
            .collect();
        // Fail closed: every name on a line that isn't a comment counts as run (#780). In `code`
        // (`mentions.rs`), only one on a line that holds a word that may run it (#793). Only a
        // data file's mention is told apart (`data.rs`), so a text that names none skips the work.
        let run: Vec<String> = if next.iter().any(|path| self.data(path)) {
            let on_run_lines: HashSet<&str> = (text.lines())
                .filter(|line| match code {
                    true => super::mentions::runs_on_line(line),
                    false => !comment(line),
                })
                .flat_map(words_of)
                .filter(|word| words.contains(word))
                .collect();
            let runs: BTreeSet<String> = (on_run_lines.into_iter())
                .flat_map(|word| forms.iter().filter_map(move |from| resolve(from, word)))
                .collect();
            (next.iter())
                .filter(|path| runs.contains(*path))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        if runners.is_empty() {
            return (next, run, Vec::new(), computed);
        }
        let mut dirs: BTreeSet<String> = forms.iter().map(|from| from.to_string()).collect();
        dirs.extend(
            named
                .into_iter()
                .filter(|path| crate::tree::is_dir(self.root, Path::new(path)).unwrap_or(false)),
        );
        // The scripts the text's package-manager commands run (#816).
        let syntax = super::super::npm::syntax(file, text);
        let selection = super::super::npm::select_in(text, syntax);
        // The targets the text's `make` runs, which a makefile is read for.
        let goals = super::super::make_goals::select(text);
        let mut runner_next = Vec::new();
        for dir in &dirs {
            for runner in &runners {
                runner_next.extend(self.runner_files(dir, runner, &selection, &goals));
            }
        }
        (next, run, runner_next, computed)
    }
}

/// The words of `text` that may name a file: split on blanks and shell punctuation, a value
/// after `=` and each part between `:`s.
fn words_of(text: &str) -> impl Iterator<Item = &str> {
    (text.split(|c: char| c.is_whitespace() || "\"'`;&|<>(),[]{}\0\u{feff}\u{fffd}".contains(c)))
        .flat_map(|word| {
            word.split_once('=')
                .map_or(word, |(_, value)| value)
                .split(':')
        })
        .filter(|word| !word.is_empty() && !word.starts_with('-'))
}

/// Each quoted span of `text` that holds a blank and no expansion or escape
/// (`"tools/my setup.sh"`): one name, which [`words_of`] splits (#570).
fn quoted_with_space(text: &str) -> impl Iterator<Item = &str> {
    static QUOTED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#""([^"$`\\\n]* [^"$`\\\n]*)"|'([^'\n]* [^'\n]*)'"#)
            .expect("a valid regex")
    });
    (QUOTED.captures_iter(text))
        .filter_map(|found| found.get(1).or_else(|| found.get(2)))
        .map(|span| span.as_str().trim())
        .filter(|span| !span.is_empty() && !span.starts_with('-'))
}

/// Whether `line` is a comment line: after leading blanks, it starts with `#` or `//` (#780).
/// It runs nothing in a shell, Ruby, Python, Perl or JavaScript, so a Markdown file it names is
/// only mentioned. A file named on any other line may be run there (`./docs/x.md`, a `\`
/// continuation, `eval` of a value read on another line), so it's followed: failing closed.
fn comment(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with('#') || line.starts_with("//")
}

#[cfg(test)]
mod tests {
    use super::comment;

    #[test]
    fn only_a_comment_line_is_one() {
        for line in [
            "# See docs/x.md",
            "   # (docs/jobs.md)",
            "// docs/x.md",
            "#!/bin/sh",
        ] {
            assert!(comment(line), "{line}");
        }
        for line in [
            "./docs/x.md",
            "See docs/x.md",
            "echo '# docs/x.md'",
            "    docs/x.md",
            "| docs/x.md | notes |",
            "/ docs/x.md",
        ] {
            assert!(!comment(line), "{line}");
        }
    }
}
