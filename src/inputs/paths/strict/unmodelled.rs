//! Writes whose path cigen can't see (#564). A skip is stale only when what a step leaves can
//! differ between runs with the same hash. A literal `touch`, `chmod`, `mkdir` or `rm` does the
//! same on every run wherever its path leads, so it doesn't count; one whose path is built from a
//! value cigen can't see may change something else each run, so it does: `touch "$OUT"`,
//! `rm -rf "$(cat list)"`, `rm -rf ~/.cache/*` (a glob outside the project matches what's there),
//! and `DESTDIR=$X make install`. The commands that change files and run none (`rm`, `mkdir`,
//! `touch`) may hold a value cigen can't see (`expansions::RUN_NOTHING`), so this is where such a
//! value is read; other programs refuse one already (`Why::Unseen`). A download to, or an edit of,
//! a file outside the project counts in `writers` (`edits_outside`).

use std::collections::BTreeSet;

use super::lex::Word;
use super::{Parser, Refusal, Rules};
use crate::inputs::paths::ROOT;
use crate::inputs::paths::strict::why::Why;

/// Programs that change the files they name and run none of them.
const CHANGES_FILES: &[&str] = &[
    "rm", "rmdir", "mkdir", "touch", "chmod", "chown", "chgrp", "chattr", "setfacl", "mkfifo",
    "mknod", "unlink", "shred",
];

/// Variables cigen knows the value of where a path starts: the home directory, the runner's
/// temporary directories, its tool cache, Cargo's home and the directory the command runs in.
const SEEN: &[&str] = &[
    "HOME",
    "RUNNER_TEMP",
    "RUNNER_TOOL_CACHE",
    "TMPDIR",
    "CARGO_HOME",
    "PWD",
];

/// Commands whose output cigen knows the kind of: the current directory, a new temporary file or
/// folder (a fresh name on every run that nothing else uses) and pip's cache.
const SEEN_OUTPUT: &[&str] = &[
    "$(pwd)",
    "`pwd`",
    "$(mktemp)",
    "$(mktemp -d)",
    "`mktemp`",
    "`mktemp -d`",
    "$(pip cache dir)",
    "$(pip3 cache dir)",
];

/// Parts of a variable's name that say it holds a path (`DESTDIR`, `PIP_TARGET`, `BINDIR`,
/// `INSTALL_PATH`, `CARGO_INSTALL_ROOT`): a program may write where one points.
const PLACE_PARTS: &[&str] = &[
    "DIR", "PATH", "ROOT", "PREFIX", "TARGET", "DEST", "HOME", "BIN", "LOCATION", "FOLDER", "OUT",
    "PLACE", "CACHE",
];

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

    /// Refuses an assignment before a program that may name where it writes when its value is
    /// one cigen can't see (`DESTDIR=$X make install`, `PIP_TARGET=$X pip install x`): one
    /// whose name says it holds a path ([`PLACE_PARTS`]), or whose value holds a `/`.
    pub(super) fn record_place_assignments(
        &self,
        assignments: &[Word],
        at: usize,
    ) -> Result<(), Refusal> {
        let unseen = assignments.iter().any(|word| {
            let (name, value) = word.text.split_once('=').unwrap_or_default();
            let upper = name.to_ascii_uppercase();
            // A search list that adds to itself (`PATH=/usr/local/go/bin:$PATH`) holds what it held.
            let added = (value.split(':'))
                .filter(|part| {
                    ![format!("${name}"), format!("${{{name}}}")].contains(&part.to_string())
                })
                .collect::<Vec<_>>()
                .join(":");
            (PLACE_PARTS.iter().any(|part| upper.contains(part))
                || outside_commands(&added).contains('/'))
                && self.unseen_path(word)
                && unseen_text(&added, self.rules, &self.values)
        });
        if unseen {
            return Err((Why::UnseenTarget, at));
        }
        Ok(())
    }

    /// Whether `word` holds a value cigen can't see (`unseen_value`).
    fn unseen_path(&self, word: &Word) -> bool {
        unseen_value(word, self.rules, &self.values)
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

/// Whether `word` holds a value cigen can't see: a variable other than [`SEEN`], the workspace
/// or one of `known` (`values::leading`), or a command's output.
pub(super) fn unseen_value(word: &Word, rules: &Rules, known: &BTreeSet<String>) -> bool {
    if !word.expands && !word.text.contains('`') {
        return false;
    }
    if super::expansions::token_only(word) {
        return false;
    }
    unseen_text(&word.text, rules, known)
}

/// Whether `text` holds a value cigen can't see (`unseen_value`), read as text.
fn unseen_text(text: &str, rules: &Rules, known: &BTreeSet<String>) -> bool {
    let mut text = rules.rooted(text.trim_matches(['"', '\'']));
    for seen in SEEN_OUTPUT.iter().chain([&ROOT]) {
        text = text.replace(seen, "");
    }
    for name in SEEN.iter().copied().chain(known.iter().map(String::as_str)) {
        text = without_variable(&text, name);
    }
    text.contains(['$', '`'])
}

/// `text` without the commands its substitutions run (`$(…)`, `` `…` ``): a `/` there is the
/// command's, not the value's (`n=$(compgen -G 'tools/x*' | wc -l)`).
fn outside_commands(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut backtick = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '`' {
            backtick = !backtick;
        } else if c == '$' && chars.peek() == Some(&'(') && !backtick {
            chars.next();
            depth += 1;
        } else if c == '(' && depth > 0 {
            depth += 1;
        } else if c == ')' && depth > 0 {
            depth -= 1;
        } else if depth == 0 && !backtick {
            out.push(c);
        }
    }
    out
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
