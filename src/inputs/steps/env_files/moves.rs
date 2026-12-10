//! Where a file's text moves before it runs something (#556): the directory after `cd` or
//! `pushd`, or after an option that names the directory a program runs in (`-C`, `--directory`,
//! `--prefix`, `--cwd`, `--dir`, `--chdir`, `--cd`, and sudo's `-D`: `cd sub; sh ../tools/b.sh`,
//! `make -C sub`, `npm --prefix pkg run setup`, `uv --directory sub run`). A script it then runs
//! finds its relative names and its task runner's files there, so the search adds each to the
//! directories it resolves from (`scan.rs`), all the way down the chain. A literal option value
//! counts for any program: one that doesn't move by it only adds a directory to search.
//!
//! A target with anything computed (a variable, a command substitution, a backquote, a home
//! directory's `~`) counts as a write, since cigen can't know where it leads: the value a
//! variable holds may come from the job's environment, a sourced file, `read`, a loop or make's
//! command line. `$PWD` and make's `$(CURDIR)` are where the command runs, and so is npm's
//! `$INIT_CWD` in a `package.json` script, unless the text assigns one of them. A computed
//! option value counts as a write for any program but one known to take the option for
//! something else (`tar -C $(TMP)`, `cmake --prefix "$P"`). A literal absolute move (`cd
//! /home/runner/work/r/r/sub`) isn't followed: it leads outside the project's paths as cigen
//! reads them.

use once_cell::sync::Lazy;
use regex::Regex;

/// Words after which the next word is a directory to run in.
const MOVES: &[&str] = &["cd", "pushd"];

/// Options that name the directory a program runs in.
const OPTIONS: &[&str] = &[
    "-C",
    "--directory",
    "--prefix",
    "--cwd",
    "--dir",
    "--chdir",
    "--cd",
];

/// Programs known to move by those options (and sudo by `-D`): a computed value refuses in one
/// of their commands, whatever else the command holds.
const MOVERS: &[&str] = &[
    "make", "gmake", "git", "npm", "npx", "pnpm", "pnpx", "yarn", "bun", "bunx", "corepack", "env",
    "just", "task", "uv", "uvx", "mise", "poetry", "deno", "sudo",
];

/// Programs known to take those options for something other than where they run (an archive's
/// or a copy's destination, an install prefix): a computed value in their commands doesn't
/// refuse. Any other program's does (#556 round 7: `start-stop-daemon --chdir "$D"`).
const NOT_MOVERS: &[&str] = &[
    "tar",
    "gtar",
    "bsdtar",
    "unzip",
    "zip",
    "cp",
    "mv",
    "rsync",
    "scp",
    "install",
    "ln",
    "pip",
    "pip3",
    "cmake",
    "configure",
    "promu",
    "gem",
];

/// A text that assigns one of the names [`HERE`] reads makes it a variable like any other.
static ASSIGNS_HERE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:^|[^A-Za-z0-9_])(?:PWD|INIT_CWD|CURDIR)\s*(?:::=|:=|\?=|\+=|=)")
        .expect("a valid regex")
});

/// Characters around a word that aren't part of it: quotes, brackets, a JSON string's comma.
const AROUND: &[char] = &['"', '\'', '(', ')', '[', ']', '{', '}', ','];

/// Where the command runs, in each spelling: the shell's and make's variables.
const HERE: &[&str] = &["${PWD}", "$PWD", "$(CURDIR)", "${CURDIR}", "$(PWD)"];

/// npm's: where `npm run` started, set only for a `package.json` script.
const NPM_HERE: &[&str] = &["${INIT_CWD}", "$INIT_CWD"];

/// The directories `text` names to move into, as written (`sub`, `../pkg`). `None` when one is
/// computed (`cd "$D"`, `cd "$(git rev-parse --show-toplevel)"`, `` cd `pwd` ``, `make -C $(D)`,
/// `cd ~/sub`). `npm`: the text is a `package.json`'s, where `$INIT_CWD` is set.
pub(super) fn moves(text: &str, npm: bool) -> Option<Vec<String>> {
    let mut here: Vec<&str> = HERE.to_vec();
    if npm {
        here.extend(NPM_HERE);
    }
    if ASSIGNS_HERE.is_match(text) {
        here.clear();
    }
    let bare = |word: &str| word.trim_matches(AROUND).to_string();
    let mut found = Vec::new();
    for command in text.split(|c: char| ";&|\n\0\u{feff}\u{fffd}".contains(c)) {
        let words: Vec<&str> = (command.split_whitespace())
            .filter(|word| !word.is_empty())
            .collect();
        // A program by path or by a make variable named after it (`$(PROMU)`, `$(MAKE)`).
        let program = |word: &&str| {
            let word = bare(word);
            let word = word.rsplit('/').next().unwrap_or_default();
            word.trim_start_matches(['$', '(', '{']).to_lowercase()
        };
        let mover = words
            .iter()
            .any(|word| MOVERS.contains(&program(word).as_str()));
        let sudo = words.iter().any(|word| program(word) == "sudo");
        let not_mover = words
            .iter()
            .any(|word| NOT_MOVERS.contains(&program(word).as_str()));
        let mover = mover || !not_mover;
        for (at, word) in words.iter().enumerate() {
            let word = bare(word);
            let next = || words.get(at + 1).map(|next| next.to_string());
            let (value, refuses) = if MOVES.contains(&word.as_str()) {
                // `cd -P sub`, `cd -- sub`, `pushd -n sub`: the operand comes after the options.
                let operand = (words[at + 1..].iter())
                    .find(|next| !next.starts_with('-') || **next == "-")
                    .map(|next| next.to_string());
                (operand, true)
            } else if OPTIONS.contains(&word.as_str()) || (sudo && word == "-D") {
                (next(), mover)
            } else if let Some((flag, value)) = word.split_once('=')
                && OPTIONS.contains(&flag)
            {
                (Some(value.to_string()), mover)
            } else if let Some(value) = (word.strip_prefix("-C"))
                .or_else(|| word.strip_prefix("-D").filter(|_| sudo))
                .filter(|value| !value.is_empty())
            {
                (Some(value.to_string()), mover)
            } else {
                (None, false)
            };
            let Some(value) = value else {
                continue;
            };
            match target(&value, &here) {
                Some(value) if !value.is_empty() && !value.starts_with('-') => found.push(value),
                Some(_) => {}
                None if refuses => return None,
                None => {}
            }
        }
    }
    Some(found)
}

/// The directory `value` names, its quotes and escapes taken out (`"su"b` is `sub`), and
/// where the command runs put in for `$PWD` and its kind. `None` when anything else in it is
/// computed.
fn target(value: &str, heres: &[&str]) -> Option<String> {
    let mut value = value.trim_matches(AROUND).to_string();
    // A home directory (`~/sub`, `~user`): outside the project, where its files lead isn't known.
    if value.starts_with('~') {
        return None;
    }
    for here in heres {
        // Only the whole name: `$PWD_OLD` is another variable.
        while let Some(at) = value.find(here) {
            let after = value[at + here.len()..].chars().next();
            if after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                return None;
            }
            value.replace_range(at..at + here.len(), ".");
        }
    }
    if value.contains(['$', '`']) {
        return None;
    }
    Some(value.replace(['"', '\'', '\\'], ""))
}

#[cfg(test)]
mod tests;
