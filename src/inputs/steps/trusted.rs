//! A step whose refusal is a note rather than a reason the job runs: trusted
//! (`trust_inputs`), or set aside (`strict_inputs: false`). The grammar stopped reading its
//! script at the refusal, so the step is taken not to move, and cigen hashes more of what it may
//! read than it would for a script it read: the files it names, looked up from where it starts,
//! the globs among its words as patterns, its words that start from `$PWD`, and every file under
//! a tracked directory it names.

use super::Walk;
use crate::inputs::paths::Move;
use std::collections::BTreeSet;

impl Walk<'_> {
    /// The moves of a script the grammar read as `moves`: when its refusal becomes a note
    /// ([`Walk::lenient`]), the refusal is recorded for the step and the step is taken not to
    /// move. Returns the moves, and whether a refusal became a note.
    pub(super) fn lenient_moves(&mut self, moves: Vec<Move>) -> (Vec<Move>, bool) {
        let [Move::Unreadable(why)] = moves.as_slice() else {
            return (moves, false);
        };
        if !self.lenient() {
            return (moves, false);
        }
        self.unplaced.insert(why.clone());
        (vec![Move::End], true)
    }
}

/// The words of an unread step that look like globs of project paths (`tools/*.sh`):
/// the grammar didn't read which of them decide what the step does, so each is hashed as a
/// pattern of tracked files, as a `compgen -G` glob is.
pub(super) fn globs(tokens: &[String]) -> BTreeSet<String> {
    tokens
        .iter()
        .map(|token| token.trim_start_matches("./"))
        .filter(|token| {
            token.contains(['*', '?'])
                && !token.starts_with(['/', '-'])
                && token
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_./*?-".contains(c))
                && !token.split('/').any(|part| part == "..")
        })
        .map(str::to_string)
        .collect()
}

/// How a shell names the directory it's in, at the start of a word.
const HERE: [&str; 4] = ["$PWD", "${PWD}", "$(pwd)", "`pwd`"];

/// The words of an unread step that start from the directory it runs in (`$PWD/x`,
/// `${PWD}/x`, `$(pwd)/x`, `` `pwd`/x ``, also after `=` or `:`), written from there (`x`, or
/// `.` for the directory itself): such a step is taken not to change directory
/// ([`Walk::lenient_moves`]), so it's where the step starts, and its files are looked up from there.
pub(super) fn from_working_directory(tokens: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for token in tokens {
        let mut word = token.clone();
        for here in HERE {
            word = relative_to_here(&word, here);
        }
        if word != *token {
            out.push(word);
        }
    }
    out
}

/// `word` with `here` at the start of it, or after `=` or `:`, and followed by `/` or the end,
/// taken out (`.` when nothing follows).
fn relative_to_here(word: &str, here: &str) -> String {
    let mut out = String::new();
    let mut rest = word;
    while let Some(at) = rest.find(here) {
        out.push_str(&rest[..at]);
        let after = &rest[at + here.len()..];
        let starts_word = out.is_empty() || out.ends_with(['=', ':']);
        match after.strip_prefix('/') {
            Some(path) if starts_word => {
                rest = path;
                continue;
            }
            None if starts_word && after.is_empty() => out.push('.'),
            _ => out.push_str(here),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The commands that may move a shell, or run text that does (`eval "$GO"`, `. ./env.sh`).
const MOVERS: [&str; 5] = ["cd", "pushd", "popd", "eval", "source"];

/// Whether a step's `text` may change the directory its shell is in: a word that is one of
/// [`MOVERS`] anywhere in it (quoted, in a flag or a path too), or a `.` command. Any such
/// word counts, so a step that only mentions one is read as moving, which hashes more.
pub(super) fn may_move(text: &str) -> bool {
    let word = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| MOVERS.contains(&word));
    let dot = text
        .split(['\n', ';', '&', '|', '(', ')', '{', '}', '`'])
        .any(|command| {
            let command = command.trim_start();
            command == "." || command.starts_with(". ") || command.starts_with(".\t")
        });
    word || dot
}

mod sources;
pub(super) use sources::{accepted, sourced_paths, sources};

impl Walk<'_> {
    /// The tracked directories the words `named` of an unread step name, from any of
    /// `dirs` (`cp -r tools /usr/local/tools`), and `.` for each of `here`, where it may be
    /// (`pip install -e .` under `working-directory: sub` is `sub`, never the root, unless it
    /// may move: [`may_move`]): the grammar
    /// never read what the step does with them, so every file under each is hashed (`<dir>/**`,
    /// `**` for the root).
    pub(super) fn unread_directories(
        &mut self,
        root: &std::path::Path,
        named: &BTreeSet<&str>,
        dirs: &BTreeSet<String>,
        here: &BTreeSet<String>,
    ) {
        for word in named {
            if word.trim_end_matches('/') == "." {
                for dir in here {
                    self.unread_directory(root, word, dir, super::step_patterns::UNREAD_DIRECTORY);
                }
                continue;
            }
            for dir in dirs {
                let found = crate::inputs::paths::resolve_each(dir, word);
                for relative in found {
                    let why = super::step_patterns::UNREAD_DIRECTORY;
                    self.unread_directory(root, word, &relative, why);
                }
            }
        }
    }

    /// [`Walk::unread_directories`] for one path, `relative` to the root (`""` for it): every
    /// file under it, an input for the reason `why`.
    pub(super) fn unread_directory(
        &mut self,
        root: &std::path::Path,
        word: &str,
        relative: &str,
        why: &'static str,
    ) {
        if relative.is_empty() {
            self.add_pattern("**".to_string(), why);
            return;
        }
        if let Some(link) = super::links_out::link_out_of(root, relative) {
            self.unplaced.insert(format!(
                "`{word}`, through `{link}`, a symbolic link out of the project"
            ));
            return;
        }
        let relative =
            crate::inputs::real_path(root, relative).unwrap_or_else(|| relative.to_string());
        if let Some(submodule) = self.submodule_holding(&relative) {
            self.files.insert(submodule);
            return;
        }
        match crate::tree::is_dir(root, std::path::Path::new(&relative)) {
            Ok(true) => {
                let pattern = format!("{relative}/**");
                self.add_pattern(pattern, why);
            }
            Ok(false) => {}
            Err(error) => {
                self.unplaced.insert(format!("`{relative}`: {error}"));
            }
        }
    }
}
