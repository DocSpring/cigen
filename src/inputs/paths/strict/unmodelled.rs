//! Writes whose path cigen can't see (#564). A skip is stale only when what a step leaves can
//! differ between runs with the same hash. A literal `touch`, `chmod`, `mkdir` or `rm` does the
//! same on every run wherever its path leads, so it doesn't count; one whose path is built from a
//! value cigen can't see may change something else each run, so it does: `touch "$OUT"`,
//! `rm -rf "$(cat list)"`, `rm -rf ~/.cache/*` (a glob outside the project matches what's there),
//! and `DESTDIR=$X make install`. The commands that change files and run none (`rm`, `mkdir`,
//! `touch`) may hold a value cigen can't see (`expansions::RUN_NOTHING`), so this is where such a
//! value is read; other programs refuse one already (`Why::Unseen`). A download to, or an edit of,
//! a file outside the project counts in `writers` (`edits_outside`).

use super::lex::Word;
use super::{Parser, Refusal};
use crate::inputs::paths::ROOT;
use crate::inputs::paths::strict::why::Why;

/// Programs that change the files they name and run none of them.
const CHANGES_FILES: &[&str] = &[
    "rm", "rmdir", "mkdir", "touch", "chmod", "chown", "chgrp", "chattr", "setfacl", "mkfifo",
    "mknod", "unlink", "shred",
];

/// Variables cigen knows the value of where a path starts: the home directory, the runner's
/// temporary directory and the directory the command runs in.
const SEEN: &[&str] = &[
    "${HOME}",
    "$HOME",
    "${RUNNER_TEMP}",
    "$RUNNER_TEMP",
    "${PWD}",
    "$PWD",
    "$(pwd)",
    "`pwd`",
];

/// Variables that name where a program installs what it builds (`DESTDIR`, `PREFIX`, `GOBIN`),
/// and endings that do (`CARGO_INSTALL_ROOT`, `PIP_INSTALL_DIR`). A name that only reads
/// (`MODEL_DIR`) isn't one.
const PLACES: &[&str] = &["DESTDIR", "PREFIX", "GOBIN"];
const PLACE_ENDINGS: &[&str] = &["INSTALL_ROOT", "INSTALL_DIR", "INSTALL_PREFIX"];

impl Parser<'_> {
    /// Refuses the command `program` with `args` when it changes a file at a path cigen can't
    /// see.
    pub(super) fn record_unmodelled(
        &self,
        program: &str,
        args: &[Word],
        at: usize,
    ) -> Result<(), Refusal> {
        if !CHANGES_FILES.contains(&program) {
            return Ok(());
        }
        let unseen = args
            .iter()
            .filter(|word| !word.text.starts_with('-') || word.text.contains('='))
            .any(|word| self.unseen_path(word) || self.outside_glob(word));
        if unseen {
            return Err((Why::UnseenTarget, at));
        }
        Ok(())
    }

    /// Refuses an assignment before a program that names where it writes (`DESTDIR=$X make
    /// install`) when its value is one cigen can't see.
    pub(super) fn record_place_assignments(
        &self,
        assignments: &[Word],
        at: usize,
    ) -> Result<(), Refusal> {
        let unseen = assignments.iter().any(|word| {
            let name = word.text.split('=').next().unwrap_or_default();
            (PLACES.contains(&name) || PLACE_ENDINGS.iter().any(|ending| name.ends_with(ending)))
                && self.unseen_path(word)
        });
        if unseen {
            return Err((Why::UnseenTarget, at));
        }
        Ok(())
    }

    /// Records whether each name `assignments` give a value holds one cigen sees.
    pub(super) fn record_values(&mut self, assignments: &[Word]) {
        for word in assignments.iter().filter(|word| word.assignment) {
            let Some((name, _)) = word.text.split_once('=') else {
                continue;
            };
            let seen = !self.unseen_path(word);
            let entry = self.values.entry(name.to_string()).or_insert(seen);
            *entry &= seen;
        }
    }

    /// Whether `word` holds a value cigen can't see: a variable other than [`SEEN`], the
    /// workspace or one the step gave a value cigen sees, or a command's output.
    fn unseen_path(&self, word: &Word) -> bool {
        if !word.expands && !word.text.contains('`') {
            return false;
        }
        if super::expansions::token_only(word) {
            return false;
        }
        let mut text = self.rules.rooted(word.text.trim_matches(['"', '\'']));
        for seen in SEEN.iter().chain([&ROOT]) {
            text = text.replace(seen, "");
        }
        for (name, _) in self.values.iter().filter(|(_, seen)| **seen) {
            text = without_variable(&text, name);
        }
        text.contains(['$', '`'])
    }

    /// Whether `word` is a glob outside the project: it matches whatever is there on the runner.
    fn outside_glob(&self, word: &Word) -> bool {
        let text = word.text.trim_matches(['"', '\'']);
        let outside = text.starts_with(['/', '~'])
            || text.starts_with("$HOME")
            || text.starts_with("${HOME}");
        word.glob && outside && !(self.rules.temporary().iter()).any(|temp| text.starts_with(temp))
    }
}

/// `text` with every use of the variable `name` (`$NAME`, `${NAME}`) taken out.
fn without_variable(text: &str, name: &str) -> String {
    let braced = format!("${{{name}}}");
    let plain = format!("${name}");
    let mut out = text.replace(&braced, "");
    let mut at = 0;
    while let Some(found) = out[at..].find(&plain) {
        let start = at + found;
        let end = start + plain.len();
        let follows = out[end..].chars().next();
        if follows.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            at = end;
        } else {
            out.replace_range(start..end, "");
            at = start;
        }
    }
    out
}
