//! The files one string of a step names, from where its step may be.

use super::parameters::Filled;
use super::{BACKSLASH, BASH_WITHOUT_ERREXIT, MAX_CDS, Starts, Walk};
use crate::inputs::paths::{
    Move, Place, Shell, cd_moves, lines_joined, may_change_directory, normalize, pops_a_link,
    resolve_each, shell_tokens, strict_moves_after, templates_restored, words,
};
use crate::templates;
use std::collections::BTreeSet;
use std::path::Path;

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
            // One budget for both: each matrix instance gets its share.
            let most = super::conditional::MOST_TEXTS / texts.len().max(1);
            for text in &texts {
                self.with_choices(text, starts, script, filled, most);
            }
            return;
        }
        self.with_choices(text, starts, script, filled, super::conditional::MOST_TEXTS);
    }

    /// `text` read once with each value its conditional expressions can give
    /// (`cond && 'a' || 'b'`, [`super::conditional`]), at most `most` times, or as it stands.
    /// Only GitHub puts an expression's value in before the shell runs: on CircleCI the text is
    /// the shell's as it stands.
    fn with_choices(
        &mut self,
        text: &str,
        starts: &Starts,
        script: bool,
        filled: bool,
        most: usize,
    ) {
        let choices = if self.rules.circleci() {
            None
        } else {
            super::conditional::instances(text, most)
        };
        match choices {
            Some(texts) => {
                for text in texts {
                    self.read(&text, starts, script, filled);
                }
            }
            None => self.read(text, starts, script, filled),
        }
    }

    /// The files `text` names, read as it stands. Text whose templates are filled already is
    /// read as written: what is left of `<<` in it is the shell's.
    fn read(&mut self, text: &str, starts: &Starts, script: bool, filled: bool) {
        let normalized = if filled {
            lines_joined(text)
        } else {
            normalize(text, self.rules.circleci())
        };
        // The globs each `compgen -G` the grammar read lists (`Carried::listed`).
        let listed = std::cell::RefCell::new(Vec::new());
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
                listed.borrow_mut().append(&mut outside.listed);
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
            let mut reached = Vec::new();
            for from in &dirs {
                if let Place::Inside(dir) = self.rules.directory(from, target)
                    && !dirs.contains(&dir)
                {
                    match crate::tree::is_dir(root, Path::new(&dir)) {
                        Ok(true) => reached.push(dir),
                        Ok(false) => {}
                        Err(error) => {
                            self.unplaced.insert(format!("`{dir}`: {error}"));
                            return;
                        }
                    }
                }
            }
            dirs.extend(reached);
        }
        // A glob `compgen -G` matches: whether a tracked file matches it decides the step.
        for glob in listed.borrow().iter() {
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
                // A symbolic link out of the project (`tools/x.log -> /etc/apt/apt.conf.d/x`)
                // makes a project path name a file outside it, which a write may reach.
                if let Some(link) = link_out_of(root, &relative) {
                    self.unplaced.insert(format!(
                        "`{word}`, through `{link}`, a symbolic link out of the project"
                    ));
                    continue;
                }
                // A path through a link inside the project (`bin/run.sh`, `bin -> scripts`) is
                // the file it leads to (`scripts/run.sh`): named the same in a full checkout and
                // a sparse one, which may have left the link's target out of the disk.
                let relative = super::super::real_path(root, &relative).unwrap_or(relative);
                // A file inside a submodule counts by the submodule's pin, as git tracks it,
                // whether the submodule is checked out or not.
                if let Some(submodule) = self.submodule_holding(&relative) {
                    self.files.insert(submodule);
                    continue;
                }
                // An ignored file isn't one: CI's checkout never has it. One cigen can't read
                // (a sparse checkout left it out) makes the job run.
                match crate::tree::is_file(root, Path::new(&relative)) {
                    Ok(true) => {
                        if script {
                            self.notes_env_file(root, &relative);
                        }
                        self.files.insert(relative);
                    }
                    Ok(false) => {}
                    Err(error) => {
                        self.unplaced.insert(format!("`{relative}`: {error}"));
                    }
                }
            }
        }
    }
}

impl Walk<'_> {
    /// Notes for later steps that the file `relative` a step names mentions an environment
    /// file (`$GITHUB_PATH`): a script that writes one changes their `PATH` or environment where
    /// cigen can't read it (#523). One cigen can't read counts as one that does.
    fn notes_env_file(&self, root: &Path, relative: &str) {
        let mentions = match crate::tree::read_to_string(root, Path::new(relative)) {
            Ok(Some(text)) => crate::inputs::paths::mentions_env_file(&text),
            Ok(None) => false,
            Err(_) => true,
        };
        if mentions {
            self.outside_written.borrow_mut().env_file = true;
        }
    }
}

/// The first symbolic link on the way to `relative` (a path in the project) that leads out of
/// `root`, or nowhere.
fn link_out_of(root: &std::path::Path, relative: &str) -> Option<String> {
    let mut prefix = std::path::PathBuf::new();
    for part in relative.split('/').filter(|part| !part.is_empty()) {
        prefix.push(part);
        let path = root.join(&prefix);
        // tree: whether a path the checkout has is a symbolic link
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            return None;
        };
        // tree: the metadata just read, of a path the checkout has
        if meta.file_type().is_symlink() {
            // A link git ignores isn't in CI's checkout; one cigen can't ask about counts as
            // one out.
            match crate::tree::entry(root, &prefix) {
                Ok(crate::tree::Entry::Ignored) => return None,
                Ok(_) => {}
                Err(_) => return Some(prefix.to_string_lossy().into_owned()),
            }
            // tree: where a tracked link leads
            let inside = match (path.canonicalize(), root.canonicalize()) {
                (Ok(target), Ok(root)) => target.starts_with(root),
                // Its target isn't on disk: a sparse checkout left it out, or it doesn't exist.
                // Walked from git as a full checkout would follow it, it's inside when it leads
                // to something git tracks there.
                (Err(_), Ok(root)) => crate::hashing::resolve_path(&root, &root.join(&prefix))
                    .ok()
                    .flatten()
                    .and_then(|target| target.strip_prefix(&root).ok().map(Path::to_path_buf))
                    .is_some_and(|target| crate::tree::exists(&root, &target).unwrap_or(false)),
                _ => false,
            };
            if !inside {
                return Some(prefix.to_string_lossy().into_owned());
            }
        }
    }
    None
}
