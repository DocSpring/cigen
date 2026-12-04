//! The moves a script makes, from its shell words: each `cd`, `pushd` and `popd`, each
//! subshell, and [`Move::Lost`] for anything that changes directory in a way cigen doesn't
//! follow.

use super::ROOT;
use super::shell::SEPARATORS;
use once_cell::sync::Lazy;
use regex::Regex;

/// A move a script makes between directories, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::inputs) enum Move {
    /// `cd <target>`
    Cd(String),
    /// `pushd <target>`: remembers where it was, then moves
    Push(String),
    /// `popd`: back to where the last `pushd` was
    Pop,
    /// `cd -`: back to where the last move was
    Back,
    /// A subshell starts: where it ends, the directory is what it was here
    Open,
    /// The subshell ends
    Close,
    /// A change of directory cigen doesn't follow, as written: what follows it can't be placed
    Lost(String),
}

/// Words that come before a command without ending its command position.
const PREFIXES: &[&str] = &[
    "if", "then", "else", "elif", "do", "while", "until", "!", "{", "time", "exec", "builtin",
    "command", "eval",
];

/// A word that holds a command changing directory: a `cd` inside a quoted script (`bash -c
/// 'cd a && …'`) or a substitution (`$(cd a && pwd)`) cigen doesn't look into.
static CHANGES_DIRECTORY: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?i)(?:^|[\s;&|(`'"{])(?:cd|pushd|popd|chdir|set-location|push-location|pop-location|sl)(?:$|[\s;&|)`'"}])"#,
    )
    .expect("a valid regex")
});

/// The moves in `tokens` (from [`shell_tokens`]), in order. A `cd` counts where a command starts.
/// Flags (`cd -P`, cmd's `cd /d`) are skipped; a bare `cd` moves home (`~`);
/// `cd "$(git rev-parse --show-toplevel)"` moves to the root. These are [`Move::Lost`]: a `cd` in
/// a pipeline or in the background (it doesn't last), one followed by `||` and anything but
/// `exit`, `return` or `false` (it may not have happened), `pushd` with no directory or a
/// stack position, `popd` with arguments, one in a `case` branch, PowerShell's own location
/// commands, and a word that holds a `cd` cigen doesn't look into.
pub(in crate::inputs) fn cd_moves(tokens: &[String], windows: bool) -> Vec<Move> {
    let mut moves = Vec::new();
    let mut command_position = true;
    // Inside `case … esac`, a `)` (or `(`) marks a pattern, and a branch may not run.
    let mut cases = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        if SEPARATORS.contains(&token.as_str()) {
            match token.as_str() {
                "(" if cases == 0 => moves.push(Move::Open),
                ")" if cases == 0 => moves.push(Move::Close),
                _ => {}
            }
            command_position = true;
            continue;
        }
        if command_position {
            match token.as_str() {
                "case" => cases += 1,
                "esac" => cases = cases.saturating_sub(1),
                _ => {}
            }
        }
        let name = if windows {
            token.to_ascii_lowercase()
        } else {
            token.clone()
        };
        let is_move =
            matches!(name.as_str(), "cd" | "pushd" | "popd") || (windows && name == "chdir");
        if !(command_position && is_move) {
            if CHANGES_DIRECTORY.is_match(token) {
                moves.push(Move::Lost(token.clone()));
            }
            command_position =
                command_position && (PREFIXES.contains(&name.as_str()) || is_assignment(token));
            continue;
        }
        command_position = false;
        let end = tokens[index + 1..]
            .iter()
            .position(|token| SEPARATORS.contains(&token.as_str()))
            .map_or(tokens.len(), |at| index + 1 + at);
        let args: Vec<&str> = tokens[index + 1..end]
            .iter()
            .map(String::as_str)
            .filter(|arg| {
                let flag = arg.starts_with('-') && *arg != "-" && !is_stack_position(arg);
                !(flag || (windows && arg.eq_ignore_ascii_case("/d")))
            })
            .collect();
        let before = segment_start(tokens, index);
        let lasts = before != Some("|") && tokens.get(end).map(String::as_str) != Some("|");
        let happens = tokens.get(end).map(String::as_str) != Some("||")
            || tokens
                .get(end + 1)
                .is_some_and(|next| matches!(next.as_str(), "exit" | "return" | "false"));
        let written = || tokens[index..end].join(" ");
        // `pushd -n` and `popd -n` change only the stack: any option of theirs is lost.
        let stack_option = matches!(name.as_str(), "pushd" | "popd")
            && tokens[index + 1..end]
                .iter()
                .any(|arg| arg.starts_with(['-', '+']));
        if !lasts || !happens || stack_option || cases > 0 {
            moves.push(Move::Lost(written()));
            continue;
        }
        let target = |target: &str| {
            if target == "$(git rev-parse --show-toplevel)" {
                ROOT.to_string()
            } else {
                target.to_string()
            }
        };
        moves.push(match (name.as_str(), args.as_slice()) {
            ("popd", []) => Move::Pop,
            ("pushd", [dir]) if *dir != "-" && !is_stack_position(dir) => Move::Push(target(dir)),
            ("cd" | "chdir", []) => Move::Cd("~".to_string()),
            ("cd" | "chdir", ["-"]) => Move::Back,
            ("cd" | "chdir", [dir]) => Move::Cd(target(dir)),
            _ => Move::Lost(written()),
        });
    }
    moves
}

/// The separator before the command at `index`, if any.
fn segment_start(tokens: &[String], index: usize) -> Option<&str> {
    tokens[..index]
        .iter()
        .rev()
        .find(|token| SEPARATORS.contains(&token.as_str()))
        .map(String::as_str)
}

/// `+N` or `-N`: a position in the directory stack.
fn is_stack_position(arg: &str) -> bool {
    arg.len() > 1 && arg.starts_with(['+', '-']) && arg[1..].chars().all(|c| c.is_ascii_digit())
}

/// `NAME=value` before a command.
fn is_assignment(token: &str) -> bool {
    token.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !name.starts_with(|c: char| c.is_ascii_digit())
    })
}
