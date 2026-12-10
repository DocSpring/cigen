//! Where a file's text moves before it runs something (#556): the directory after `cd` or
//! `pushd`, or after `-C`, `--directory`, `--prefix`, `--cwd` or `--dir` in a command of a
//! program that moves by them (`cd sub; sh ../tools/b.sh`, `make -C sub`, `npm --prefix pkg run
//! setup`). A script it then runs finds its relative names and its task runner's files there,
//! so the search adds each to the directories it resolves from (`scan.rs`), all the way down
//! the chain.
//!
//! A target with a variable takes each literal value the same text assigns it (`D=sub`,
//! `UI_PATH = web/ui`); `$PWD` and npm's `$INIT_CWD` are where the command runs. Any other
//! (a command substitution, a variable assigned a computed value or not at all) can't be known,
//! and the text counts as a write.

use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};

/// Words after which the next word is a directory to run in.
const MOVES: &[&str] = &["cd", "pushd"];

/// Options that name the directory a program runs in, and the programs that take them so.
const OPTIONS: &[&str] = &["-C", "--directory", "--prefix", "--cwd", "--dir"];
const MOVERS: &[&str] = &[
    "make", "gmake", "git", "npm", "pnpm", "yarn", "bun", "env", "just", "task",
];

/// Characters around a word that aren't part of it: quotes, brackets, a JSON string's comma.
const AROUND: &[char] = &['"', '\'', '(', ')', '[', ']', '{', '}', ','];

/// Variables that hold where the command runs.
const HERE: &[&str] = &["PWD", "INIT_CWD"];

/// A variable assigned in a shell (`D=sub`, `export D=sub`) or a Makefile (`D = sub`,
/// `D := sub`, `D ?= sub`).
static ASSIGNED: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?m)(?:^|[\s;&|])(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*)[ \t]*(?:::=|:=|\?=|\+=|=)[ \t]*([^\s;&|#]*)")
        .expect("a valid regex")
});

/// A variable in a move's target: `$D`, `${D}`, `$(D)`.
static VARIABLE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"\$(?:\{([A-Za-z_][A-Za-z0-9_]*)\}|\(([A-Za-z_][A-Za-z0-9_]*)\)|([A-Za-z_][A-Za-z0-9_]*))",
    )
    .expect("a valid regex")
});

/// The directories `text` names to move into, as written (`sub`, `../pkg`). `None` when one is
/// computed in a way cigen can't follow (`cd "$(git rev-parse --show-toplevel)"`, `` cd `pwd` ``,
/// `cd "$D"` with `D` never assigned a literal).
pub(super) fn moves(text: &str) -> Option<Vec<String>> {
    let values = assignments(text);
    let bare = |word: &str| word.trim_matches(AROUND).to_string();
    let mut found = Vec::new();
    for command in text.split(|c: char| ";&|\n\0\u{feff}\u{fffd}".contains(c)) {
        let words: Vec<&str> = (command.split_whitespace())
            .filter(|word| !word.is_empty())
            .collect();
        let mover = words.iter().any(|word| {
            let program = bare(word);
            MOVERS.contains(&program.rsplit('/').next().unwrap_or_default())
        });
        for (at, word) in words.iter().enumerate() {
            let word = bare(word);
            let value = if MOVES.contains(&word.as_str()) {
                // `cd -P sub`, `cd -- sub`, `pushd -n sub`: the operand comes after the options.
                (words[at + 1..].iter())
                    .find(|next| !next.starts_with('-') || **next == "-")
                    .map(|next| next.to_string())
            } else if !mover {
                None
            } else if OPTIONS.contains(&word.as_str()) {
                words.get(at + 1).map(|next| next.to_string())
            } else if let Some((flag, value)) = word.split_once('=')
                && OPTIONS.contains(&flag)
            {
                Some(value.to_string())
            } else {
                (word.strip_prefix("-C"))
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
            };
            let Some(value) = value else {
                continue;
            };
            for value in targets(&value, &values)? {
                let value = bare(&value);
                if !value.is_empty() && !value.starts_with('-') {
                    found.push(value);
                }
            }
        }
    }
    Some(found)
}

/// Each literal value `text` assigns a variable; a variable it ever assigns a computed value
/// (one with `$` or a backquote) holds `None`.
fn assignments(text: &str) -> BTreeMap<&str, Option<BTreeSet<String>>> {
    let mut values: BTreeMap<&str, Option<BTreeSet<String>>> = BTreeMap::new();
    for found in ASSIGNED.captures_iter(text) {
        let (name, value) = (found.get(1).map_or("", |m| m.as_str()), &found[2]);
        let value = value.trim_matches(AROUND);
        let entry = values.entry(name).or_insert_with(|| Some(BTreeSet::new()));
        match entry {
            Some(known) if !value.contains(['$', '`']) => {
                known.insert(value.to_string());
            }
            _ => *entry = None,
        }
    }
    values
}

/// The directories `value` may be: itself, or each way its variables' literal values put it.
/// `None` when it holds a command substitution, a backquote, or a variable without one.
fn targets(value: &str, values: &BTreeMap<&str, Option<BTreeSet<String>>>) -> Option<Vec<String>> {
    if value.contains('`') || value.contains("$((") {
        return None;
    }
    let mut targets = vec![value.to_string()];
    while let Some(found) = targets.iter().find_map(|target| VARIABLE.captures(target)) {
        let whole = found[0].to_string();
        let name = (1..=3)
            .find_map(|group| found.get(group))
            .map_or("", |m| m.as_str());
        let choices: Vec<String> = if HERE.contains(&name) {
            vec![".".to_string()]
        } else {
            values.get(name)?.as_ref()?.iter().cloned().collect()
        };
        if choices.is_empty() || targets.len() * choices.len() > 64 {
            return None;
        }
        let whole = whole.as_str();
        targets = (targets.iter())
            .flat_map(|target| {
                choices
                    .iter()
                    .map(move |choice| target.replacen(whole, choice, 1))
            })
            .collect();
    }
    // A command substitution (`$(git rev-parse …)`), which the pattern above doesn't read.
    (!targets.iter().any(|target| target.contains('$'))).then_some(targets)
}

#[cfg(test)]
mod tests;
