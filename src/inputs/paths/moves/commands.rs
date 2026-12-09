//! What single commands do to where a script is: `cd`, `pushd` and `popd`'s moves, `set -e` and
//! `set +e`, and the commands that change directory some other way.

use super::super::shell::{HERE_DOC, SEPARATORS, UNREADABLE};
use super::{Move, REDIRECTION};

/// The move a `cd`, `pushd`, `popd` or `chdir` with `args` makes; None for one cigen doesn't
/// follow (`pushd -n`, `pushd +1`, `popd` with arguments, two directories). Redirections are left
/// out, and so are `cd`'s flags (`-P`, cmd's `/d`).
pub(in crate::inputs::paths) fn directory_move(
    name: &str,
    args: &[String],
    windows: bool,
) -> Option<Move> {
    let mut words = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if let Some(captures) = REDIRECTION.captures(arg) {
            if captures[1].is_empty() {
                iter.next();
            }
            continue;
        }
        words.push(arg.as_str());
    }
    if matches!(name, "pushd" | "popd") {
        if words.iter().any(|word| word.starts_with(['-', '+'])) {
            return None;
        }
    } else {
        words.retain(|word| {
            let flag = word.starts_with('-') && *word != "-";
            !(flag || (windows && word.eq_ignore_ascii_case("/d")))
        });
    }
    Some(match (name, words.as_slice()) {
        ("popd", []) => Move::Pop,
        ("pushd", [dir]) => Move::Push(dir.to_string()),
        ("cd" | "chdir", []) => Move::Cd("~".to_string()),
        ("cd" | "chdir", ["-"]) => Move::Back,
        ("cd" | "chdir", [dir]) => Move::Cd(dir.to_string()),
        _ => return None,
    })
}

/// `set -e`, `set -o errexit` (Some(true)) and their `+` forms (Some(false)); None for any other
/// command.
pub(in crate::inputs::paths) fn sets_errexit(name: &str, args: &[String]) -> Option<bool> {
    if name != "set" {
        return None;
    }
    let mut errexit = None;
    // After `--` come the positional parameters, which are data (`set -- -e`).
    let options = args
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len());
    let args = &args[..options];
    for (index, arg) in args.iter().enumerate() {
        let next = args.get(index + 1).map(String::as_str);
        match arg.as_str() {
            "-o" if next == Some("errexit") => errexit = Some(true),
            "+o" if next == Some("errexit") => errexit = Some(false),
            arg if arg.starts_with('-') && !arg.starts_with("--") && arg.contains('e') => {
                errexit = Some(true)
            }
            arg if arg.starts_with('+') && arg.contains('e') => errexit = Some(false),
            _ => {}
        }
    }
    errexit
}

/// Whether a command other than `cd`, `pushd` and `popd` changes directory, or what directory
/// later moves start from, in a way cigen doesn't follow.
pub(in crate::inputs::paths) fn changes_directory_otherwise(name: &str, args: &[String]) -> bool {
    let arg = |index: usize| args.get(index).map(String::as_str);
    match name {
        // A sourced project script may `cd`; a home or absolute one (`~/.cargo/env`) is outside.
        // With no file, `.` fails and stays put: a step value of `.` (CircleCI's `root: .`) is a
        // path (#352).
        "source" | "." => arg(0).is_some_and(|script| {
            !(script.starts_with(['/', '~'])
                || script.starts_with("$HOME")
                || script.starts_with("${HOME}"))
        }),
        "env" => args
            .iter()
            .any(|arg| arg == "-C" || arg.starts_with("--chdir") || is_short(arg, 'C')),
        "make" | "gmake" => args
            .iter()
            .any(|arg| arg.starts_with("-C") || arg.starts_with("--directory")),
        // `git -C <dir>` comes before the subcommand (`git commit -C` is something else).
        "git" => args
            .iter()
            .take_while(|arg| arg.starts_with('-') || arg.contains('='))
            .any(|arg| arg.starts_with("-C")),
        // `pnpm -C <dir>` or `--dir`, before or after the command.
        "pnpm" => args
            .iter()
            .any(|arg| arg == "-C" || arg.starts_with("--dir") || is_short(arg, 'C')),
        // `docker run -w <dir>` (and `exec`, `create`, `compose run`) runs in the container's
        // directory, which may be the project mounted.
        "docker" | "podman" => {
            args.iter()
                .any(|arg| matches!(arg.as_str(), "run" | "exec" | "create"))
                && args
                    .iter()
                    .any(|arg| arg == "-w" || arg.starts_with("--workdir") || is_short(arg, 'w'))
        }
        "set-location" | "push-location" | "pop-location" | "sl" => true,
        _ => false,
    }
}

/// `-<letters>` holding `letter` (`-iC`).
fn is_short(arg: &str, letter: char) -> bool {
    arg.len() > 1 && arg.starts_with('-') && !arg.starts_with("--") && arg.contains(letter)
}

/// `NAME=value` before a command.
pub(super) fn is_assignment(token: &str) -> bool {
    token.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !name.starts_with(|c: char| c.is_ascii_digit())
    })
}

/// The index after the last word of the command at `index`.
pub(super) fn command_end(tokens: &[String], index: usize) -> usize {
    tokens[index + 1..]
        .iter()
        .position(|token| {
            SEPARATORS.contains(&token.as_str()) || token.starts_with([UNREADABLE, HERE_DOC])
        })
        .map_or(tokens.len(), |at| index + 1 + at)
}

/// The separator before the command at `index`, past any prefix words.
pub(super) fn separator_before(tokens: &[String], index: usize) -> Option<&str> {
    tokens[..index]
        .iter()
        .rev()
        .find(|token| SEPARATORS.contains(&token.as_str()))
        .map(String::as_str)
}

/// Whether the list holding the command that ends at `end` is sent to the background (`&`).
pub(super) fn list_in_background(tokens: &[String], end: usize) -> bool {
    tokens[end..]
        .iter()
        .find(|token| matches!(token.as_str(), ";" | "&" | "(" | ")"))
        .is_some_and(|token| token == "&")
}
