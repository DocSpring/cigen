//! The files one string of a step names, from where its step may be.

use super::parameters::Filled;
use super::{BACKSLASH, BASH_WITHOUT_ERREXIT, MAX_CDS, Starts, Walk};
use crate::inputs::paths::{
    Move, Place, Shell, cd_moves, lines_joined, may_change_directory, normalize, pops_a_link,
    project_glob, resolve_each, shell_tokens, strict_moves_after, templates_restored, words,
};
use crate::templates;
use std::collections::BTreeSet;

impl Walk<'_> {
    /// The files `text` names, from where the script may be when it names them. A `script`
    /// (a step's `run` or `command`) is placed only if the strict grammar reads all of it; the
    /// raw-text check can only refuse it more (a script the grammar reads as not moving, whose
    /// text may move, is refused too). Any other text is data the walker reads for paths.
    pub(super) fn text(&mut self, text: &str, starts: &Starts, script: bool) {
        // A command's parameter, from its default or a call: read the text once with each value,
        // filled by the provider's own single pass, and count what any names.
        let rules = if self.rules.circleci() {
            templates::Rules::CircleCi
        } else {
            templates::Rules::GitHub
        };
        match super::parameters::instances(text, &self.parameters, rules) {
            Filled::Texts(texts) => {
                // CircleCI is taken to fill a command's text in one pass, as the GitHub provider
                // does. Nothing proves it doesn't read a tag a value built (`<` before
                // `< parameters.x >>`), so such a text is one cigen can't see.
                let built = (rules == templates::Rules::CircleCi)
                    .then(|| {
                        texts.iter().find_map(|text| {
                            templates::named(text, rules)
                                .first()
                                .map(|tag| tag.to_string())
                        })
                    })
                    .flatten();
                if let Some(tag) = built {
                    self.unplaced.insert(format!(
                        "`<< {tag} >>`, a tag a command's parameter builds, which CircleCI may fill again"
                    ));
                    return;
                }
                for text in texts {
                    self.text_with_matrix(&text, starts, script, true);
                }
            }
            Filled::Untouched | Filled::Unknown => {
                self.text_with_matrix(text, starts, script, false);
            }
        }
    }

    /// `text` read once with each matrix value GitHub puts in, in one pass: a value put in is
    /// not read again. `filled` says the command's parameters are already in.
    fn text_with_matrix(&mut self, text: &str, starts: &Starts, script: bool, filled: bool) {
        if let Some(texts) = super::matrix::instances(text, &self.matrix) {
            for text in texts {
                self.read(&text, starts, script, filled);
            }
            return;
        }
        self.read(text, starts, script, filled);
    }

    /// The files `text` names, read as it stands. Text whose templates are filled already is
    /// read as written: what is left of `<<` in it is the shell's.
    fn read(&mut self, text: &str, starts: &Starts, script: bool, filled: bool) {
        let normalized = if filled {
            lines_joined(text)
        } else {
            normalize(text, self.rules.circleci())
        };
        let read = |shell: Shell| {
            // Under `lastpipe` the last command of a pipeline runs in this shell.
            let subshell_pipes = shell.subshell_pipes && !normalized.contains("lastpipe");
            let tokens: Vec<String> = shell_tokens(text, shell.windows)
                .iter()
                .map(|token| self.rules.rooted(token))
                .collect();
            let moves = if script {
                let mut outside = self.outside_written.borrow_mut();
                let moves =
                    strict_moves_after(&normalized, shell.windows, &self.rules, &mut outside)
                        .into_iter()
                        .map(|step| match step {
                            Move::Unreadable(why) => {
                                Move::Unreadable(templates_restored(text, &why))
                            }
                            step => step,
                        })
                        .collect::<Vec<_>>();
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
        let before = self.unplaced.clone();
        let followed = self.follow(&moves, &starts.start, errexit);
        self.name_lines(&before, text);
        let Some(root) = self.root else {
            return;
        };
        // Every directory the script might be in: those the first pass reached, existing or
        // not, then each `cd` from any of them, existing ones only.
        let mut dirs = starts.dirs.clone();
        dirs.insert(starts.start.clone());
        dirs.extend(followed);
        // A `..` after a symbolic link goes back from where the link leads, not from its name.
        let through_a_link = (targets.iter().map(|target| target.as_str()))
            .chain(words(text))
            .find(|path| dirs.iter().any(|dir| pops_a_link(root, dir, path)));
        if let Some(path) = through_a_link {
            self.unplaced
                .insert(format!("`{path}`, a `..` after a symbolic link"));
            return;
        }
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
        // A glob `compgen -G` matches: whether a tracked file matches it decides the step.
        for glob in compgen_globs(&tokens) {
            for dir in &dirs {
                let glob = glob.trim_start_matches("./");
                self.patterns.insert(match dir.as_str() {
                    "" => glob.to_string(),
                    dir => format!("{dir}/{glob}"),
                });
            }
        }
        let raw = words(text);
        let shell = tokens.iter().flat_map(|token| words(token));
        // A whole shell word too: a quoted name may hold a space (`"tools/a b.sh"`).
        let whole = tokens.iter().map(String::as_str);
        let named: BTreeSet<&str> = raw.chain(shell).chain(whole).collect();
        for word in named {
            for relative in dirs.iter().flat_map(|dir| resolve_each(dir, word)) {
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

impl Walk<'_> {
    /// Each directory word cigen couldn't place in `text` since `before`, with the line that
    /// holds it (`` `$DIR` in `cd "$DIR" && make` ``), so a warning names the step (#430).
    fn name_lines(&mut self, before: &BTreeSet<String>, text: &str) {
        let added: Vec<String> = self.unplaced.difference(before).cloned().collect();
        for entry in added {
            let Some(word) = entry
                .strip_prefix('`')
                .and_then(|rest| rest.strip_suffix('`'))
            else {
                continue;
            };
            let Some(line) = text.lines().find(|line| holds_word(line, word)) else {
                continue;
            };
            let line: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
            let line = match line.char_indices().nth(60) {
                Some((at, _)) => format!("{}…", &line[..at]),
                None => line,
            };
            self.unplaced.remove(&entry);
            self.unplaced.insert(format!("{entry} in `{line}`"));
        }
    }
}

/// Whether `line` holds `word` whole: not as part of a longer name (`$D` in `$DIR`).
fn holds_word(line: &str, word: &str) -> bool {
    let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    line.match_indices(word).any(|(at, _)| {
        let after = line[at + word.len()..].chars().next();
        !(word.ends_with(name) && after.is_some_and(name))
            && !(word.starts_with(name) && line[..at].chars().next_back().is_some_and(name))
    })
}

/// The globs `compgen -G` matches among a script's `tokens`, where they stay in the project.
fn compgen_globs(tokens: &[String]) -> impl Iterator<Item = &str> {
    tokens
        .windows(3)
        .filter(|three| three[0] == "compgen" && three[1] == "-G" && project_glob(&three[2]))
        .map(|three| three[2].as_str())
}
