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
//! option value counts as a write for any program (a list of programs that take the option for
//! something else was fooled by functions and aliases of those names, #556 round 10), but for a
//! global install's `--prefix` and an archive extractor's destination (`tar -C "$T"`, by the
//! system's `tar` alone: no function, alias, `eval`, `source` or earlier `PATH` change in the
//! text). A literal absolute move (`cd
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

/// Programs that run the command after them (and their options): the command's own program is
/// the first word after them.
const WRAPPERS: &[&str] = &[
    "sudo", "env", "nice", "command", "exec", "time", "timeout", "nohup",
];

/// Options of those wrappers that take a value (`sudo -u user`, `nice -n 5`, `env -C dir`).
const WRAPPER_VALUES: &[&str] = &[
    "-u", "-g", "-n", "-C", "-D", "-k", "-s", "-a", "--chdir", "--signal", "--user",
];

/// npm's commands that install, where `-g`/`--global` makes `--prefix` the install location.
const INSTALLS: &[&str] = &[
    "install",
    "i",
    "add",
    "ci",
    "uninstall",
    "rm",
    "update",
    "link",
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
/// `cd ~/sub`). `npm`: the text is a `package.json`'s, where `$INIT_CWD` is set. `binary`: the
/// text is a reading of a binary file's bytes (not UTF-8 and holding a NUL), where a computed
/// target in a command holding control characters or U+FFFD is more often bytes that look like
/// one (`-C…$` in a compressed file, `cd` and a backquote between control bytes in a PNG) and
/// is dropped; a computed target on a clean line refuses, and literal moves count.
#[cfg(test)]
pub(super) fn moves(text: &str, npm: bool, binary: bool) -> Option<Vec<String>> {
    let (found, computed) = all_moves(text, npm, binary);
    (!computed).then_some(found)
}

/// The literal directories `moves` returns, all of them, and whether any target is computed: a task
/// runner's file with one computed move still leads into the directories it names.
pub(super) fn all_moves(text: &str, npm: bool, binary: bool) -> (Vec<String>, bool) {
    let mut computed = false;
    let mut here: Vec<&str> = HERE.to_vec();
    if npm {
        here.extend(NPM_HERE);
    }
    if ASSIGNS_HERE.is_match(text) {
        here.clear();
    }
    let bare = |word: &str| word.trim_matches(AROUND).to_string();
    // Compact JSON (`{"scripts":{"s":"cd sub"}}`, a deno.json's tasks): each value starts a word.
    let text = text.replace("\":", "\": ").replace(",\"", ", \"");
    // What may make a name another program, read only when an extractor is found.
    let redefining = std::cell::OnceCell::new();
    let redefines = || redefining.get_or_init(|| extractors::Redefinitions::read(&text));
    let mut found = Vec::new();
    for command in text.split(|c: char| ";&|\n\u{feff}".contains(c)) {
        // Where the command ends in the text: a `PATH` change after it, outside a loop, can't
        // change which program it runs.
        let end = command.as_ptr() as usize - text.as_ptr() as usize + command.len();
        // Noise: a binary file's bytes rather than a command, judged without its comment (a
        // terminal escape after `#` doesn't make a clean `cd "$D"` noise).
        let noise = binary && words::noisy(words::uncommented(command));
        let command = command.replace('\0', " ");
        let words: Vec<&str> = (command.split_whitespace())
            .filter(|word| !word.is_empty())
            .collect();
        // A program by path or by a make variable named after it (`$(PROMU)`, `$(MAKE)`).
        let program = |word: &&str| {
            let word = bare(word);
            let word = word.rsplit('/').next().unwrap_or_default();
            word.trim_start_matches(['$', '(', '{']).to_lowercase()
        };
        let sudo = words.iter().any(|word| program(word) == "sudo");
        // Only the command's own program exempts it: `start-stop-daemon --chdir "$D" --name
        // install` is start-stop-daemon's.
        let own_at = own_program(&words).unwrap_or(words.len());
        let own = words.get(own_at).map(program);
        let cmake = own.as_deref() == Some("cmake");
        // `npm install --global --prefix "$P" pkg`: a global install's location, not a directory
        // to run in. npm's `install` and the like with `-g` or `--global` (pnpm's and bun's too), or
        // `yarn global add`: the command after the program decides.
        let after = (words.get(own_at + 1..).unwrap_or_default().iter())
            .map(|word| bare(word))
            .find(|word| !word.starts_with('-'));
        let global = match own.as_deref() {
            Some("npm" | "pnpm" | "bun") => {
                after.is_some_and(|after| INSTALLS.contains(&after.as_str()))
                    && (words.iter()).any(|word| ["-g", "--global"].contains(&bare(word).as_str()))
            }
            Some("yarn") => after.as_deref() == Some("global"),
            _ => false,
        };
        // An archive extractor's own destination, when nothing in the text can make the name
        // another program (#556 round 11).
        let extractor = (words.get(own_at)).is_some_and(|word| extractors::named(&bare(word)))
            && redefines().allow(end);
        // A computed option value refuses but for a global install's `--prefix`, an
        // extractor's destination, or in noise.
        let mover = |at: usize, word: &str| {
            !noise
                && !(global && (word == "--prefix" || word.starts_with("--prefix=")))
                && !(extractor
                    && at > own_at
                    && (word.starts_with("-C")
                        || word == "--directory"
                        || word.starts_with("--directory=")))
        };
        // Backquotes open before each word, counted once (escaped ones and those in single
        // quotes aren't substitutions).
        let before = words::open_backquotes(&words);
        let opened = |at: usize| before.get(at).copied().unwrap_or_default();
        for (at, word) in words.iter().enumerate() {
            let word = bare(word);
            let next = || words.get(at + 1).map(|next| next.to_string());
            let (value, refuses) =
                if cmake && word == "chdir" && at > 0 && bare(words[at - 1]) == "-E" {
                    // `cmake -E chdir <dir> <command>` runs the command in that directory.
                    (next().map(|next| (at + 1, next)), !noise)
                } else if MOVES.contains(&word.as_str()) {
                    // `cd -P sub`, `cd -- sub`, `pushd -n sub`: the operand comes after the options.
                    let operand = (words.iter().enumerate().skip(at + 1))
                        .find(|(_, next)| !next.starts_with('-') || **next == "-")
                        .map(|(at, next)| (at, next.to_string()));
                    (operand, !noise)
                } else if OPTIONS.contains(&word.as_str()) || (sudo && word == "-D") {
                    (next().map(|next| (at + 1, next)), mover(at, &word))
                } else if let Some((flag, value)) = word.split_once('=')
                    && OPTIONS.contains(&flag)
                {
                    (Some((at, value.to_string())), mover(at, &word))
                } else if let Some(value) = (word.strip_prefix("-C"))
                    .or_else(|| word.strip_prefix("-D").filter(|_| sudo))
                    .filter(|value| !value.is_empty())
                {
                    (Some((at, value.to_string())), mover(at, &word))
                } else {
                    (None, false)
                };
            let Some((value_at, value)) = value else {
                continue;
            };
            match target(&value, &here, opened(value_at)) {
                Some(value) if !value.is_empty() && !value.starts_with('-') => found.push(value),
                Some(_) => {}
                None if refuses => computed = true,
                None => {}
            }
        }
    }
    (found, computed)
}

/// Where the command's own program is: its first word after `VAR=value` assignments and the
/// wrappers that run it (with their options). `None` when there's none.
fn own_program(words: &[&str]) -> Option<usize> {
    let assignment = |word: &str| {
        word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    let name = |word: &str| word.rsplit('/').next().unwrap_or_default().to_string();
    let mut words = words.iter().copied().enumerate();
    let mut wrapped = false;
    // `timeout 5m make`: the duration comes after timeout's options.
    let mut duration = false;
    while let Some((at, word)) = words.next() {
        if assignment(word) {
            continue;
        }
        if wrapped && word.starts_with('-') {
            if WRAPPER_VALUES.contains(&word) {
                words.next();
            }
            continue;
        }
        if duration {
            duration = false;
            continue;
        }
        if WRAPPERS.contains(&name(word).as_str()) {
            wrapped = true;
            duration = name(word) == "timeout";
            continue;
        }
        return Some(at);
    }
    None
}

/// The directory `value` names, its quotes and escapes taken out (`"su"b` is `sub`), and
/// where the command runs put in for `$PWD` and its kind. `None` when anything else in it is
/// computed. `opened`: a backquote substitution opened before the value's word.
fn target(value: &str, heres: &[&str], opened: bool) -> Option<String> {
    let mut value = value.trim_matches(AROUND).to_string();
    // A lone closing backquote ends the substitution the command sits in (`` `make -C sub` ``,
    // `` `brew --prefix libidn)` ``): it isn't part of the value. One that opens in the word
    // (`` cd sub` echo /inner` ``) starts a substitution: computed.
    if opened && value.len() > 1 && value.ends_with('`') && value.matches('`').count() == 1 {
        value = value.trim_end_matches('`').trim_matches(AROUND).to_string();
    }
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

mod extractors;
#[cfg(test)]
mod tests;
mod words;
