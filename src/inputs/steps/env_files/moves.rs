//! Where a file's text moves before it runs something (#556): the directory after `cd` or
//! `pushd`, or after an option that names the directory a program runs in (`-C`, `--directory`,
//! `--prefix`, `--cwd`, `--dir`, `--chdir`, `--cd`, and sudo's `-D`: `cd sub; sh ../tools/b.sh`,
//! `make -C sub`, `npm --prefix pkg run setup`, `uv --directory sub run`). A script it then runs
//! finds its relative names and its task runner's files there, so the search adds each to the
//! directories it resolves from (`scan.rs`), all the way down the chain. A literal option value
//! counts for any program: one that doesn't move by it only adds a directory to search.
//!
//! A target with anything computed (a variable, a command substitution, a backquote) counts as
//! a write, since cigen can't know where it leads: the value a variable holds may come from the
//! job's environment, a sourced file, `read`, a loop or make's command line. `$PWD`, npm's
//! `$INIT_CWD` and make's `$(CURDIR)` are where the command runs. A computed option value
//! counts as a write only for a program known to move by it (`make -C "$D"`), never for one
//! that doesn't (`tar -C $(TMP)`).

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

/// Programs known to move by those options (and sudo by `-D`): a computed value refuses only
/// in one of their commands.
const MOVERS: &[&str] = &[
    "make", "gmake", "git", "npm", "npx", "pnpm", "pnpx", "yarn", "bun", "bunx", "corepack", "env",
    "just", "task", "uv", "uvx", "mise", "poetry", "deno", "sudo",
];

/// Characters around a word that aren't part of it: quotes, brackets, a JSON string's comma.
const AROUND: &[char] = &['"', '\'', '(', ')', '[', ']', '{', '}', ','];

/// Where the command runs, in each spelling: the shell's and npm's variables, and make's.
const HERE: &[&str] = &[
    "${PWD}",
    "$PWD",
    "${INIT_CWD}",
    "$INIT_CWD",
    "$(CURDIR)",
    "${CURDIR}",
    "$(PWD)",
];

/// The directories `text` names to move into, as written (`sub`, `../pkg`). `None` when one is
/// computed (`cd "$D"`, `cd "$(git rev-parse --show-toplevel)"`, `` cd `pwd` ``, `make -C $(D)`).
pub(super) fn moves(text: &str) -> Option<Vec<String>> {
    let bare = |word: &str| word.trim_matches(AROUND).to_string();
    let mut found = Vec::new();
    for command in text.split(|c: char| ";&|\n\0\u{feff}\u{fffd}".contains(c)) {
        let words: Vec<&str> = (command.split_whitespace())
            .filter(|word| !word.is_empty())
            .collect();
        let program = |word: &&str| {
            bare(word)
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_string()
        };
        let mover = words
            .iter()
            .any(|word| MOVERS.contains(&program(word).as_str()));
        let sudo = words.iter().any(|word| program(word) == "sudo");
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
            match target(&value) {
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
fn target(value: &str) -> Option<String> {
    let mut value = value.trim_matches(AROUND).to_string();
    for here in HERE {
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
