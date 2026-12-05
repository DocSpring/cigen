//! The files one string of a step names, from where its step may be.

use super::{BACKSLASH, BASH_WITHOUT_ERREXIT, MAX_CDS, Starts, Walk};
use crate::inputs::paths::{
    Move, Place, Shell, cd_moves, may_change_directory, normalize, resolve, shell_tokens,
    strict_moves, words,
};
use std::collections::BTreeSet;

impl Walk<'_> {
    /// The files `text` names, from where the script may be when it names them. A `script`
    /// (a step's `run` or `command`) is placed only if the strict grammar reads all of it; the
    /// raw-text check can only refuse it more (a script the grammar reads as not moving, whose
    /// text may move, is refused too). Any other text is data the walker reads for paths.
    pub(super) fn text(&mut self, text: &str, starts: &Starts, script: bool) {
        let normalized = normalize(text, self.rules.circleci());
        let read = |shell: Shell| {
            // Under `lastpipe` the last command of a pipeline runs in this shell.
            let subshell_pipes = shell.subshell_pipes && !normalized.contains("lastpipe");
            let tokens: Vec<String> = shell_tokens(text, shell.windows)
                .iter()
                .map(|token| self.rules.rooted(token))
                .collect();
            let moves = if script {
                let moves = strict_moves(&normalized, shell.windows, subshell_pipes, &self.rules);
                let reads_a_move = moves
                    .iter()
                    .any(|step| step.changes_directory() || matches!(step, Move::Unreadable(_)));
                match may_change_directory(&normalized, subshell_pipes) {
                    Some(why) if !reads_a_move => vec![Move::Unreadable(format!(
                        "{why}, which the grammar reads as no change of directory"
                    ))],
                    _ => moves,
                }
            } else {
                cd_moves(&tokens, shell.windows)
            };
            (tokens, moves)
        };
        let (mut tokens, moves) = read(starts.shell.unwrap_or(BASH_WITHOUT_ERREXIT));
        if starts.shell.is_none() && text.contains('\\') {
            // A runner that may be Windows: the script must move the same either way.
            let (windows_tokens, windows_moves) = read(Shell {
                windows: true,
                errexit: false,
                subshell_pipes: false,
            });
            if windows_moves != moves {
                self.unplaced.insert(BACKSLASH.to_string());
                return;
            }
            tokens.extend(windows_tokens);
        }
        let changes = moves.iter().filter(|step| step.changes_directory()).count();
        if changes > MAX_CDS {
            self.unplaced.insert(format!(
                "{changes} directory changes in one step (cigen follows up to {MAX_CDS})"
            ));
            return;
        }
        let targets: Vec<&String> = moves
            .iter()
            .filter_map(|step| match step {
                Move::Cd(target) | Move::Push(target) => Some(target),
                _ => None,
            })
            .collect();
        let errexit = starts.shell.is_some_and(|shell| shell.errexit);
        let followed = self.follow(&moves, &starts.start, errexit);
        let Some(root) = self.root else {
            return;
        };
        // Every directory the script might be in: those the first pass reached, existing or
        // not, then each `cd` from any of them, existing ones only.
        let mut dirs = starts.dirs.clone();
        dirs.insert(starts.start.clone());
        dirs.extend(followed);
        for target in targets {
            let reached: Vec<String> = dirs
                .iter()
                .filter_map(|from| match self.rules.directory(from, target) {
                    Place::Inside(dir) if !dirs.contains(&dir) && root.join(&dir).is_dir() => {
                        Some(dir)
                    }
                    _ => None,
                })
                .collect();
            dirs.extend(reached);
        }
        let raw = words(text);
        let shell = tokens.iter().flat_map(|token| words(token));
        let named: BTreeSet<&str> = raw.chain(shell).collect();
        for word in named {
            for dir in &dirs {
                let Some(relative) = resolve(dir, word) else {
                    continue;
                };
                // A file inside a submodule counts by the submodule's pin, as git tracks it,
                // whether the submodule is checked out or not.
                if let Some(submodule) = self.submodule_holding(&relative) {
                    self.files.insert(submodule);
                } else if root.join(&relative).is_file() {
                    self.files.insert(relative);
                }
            }
        }
    }
}
