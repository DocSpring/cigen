//! The moves a script makes, from its shell words. Only what cigen models exactly is followed:
//! plain sequences, `&&` and `||` lists, `if … fi`, subshells, `cd`, `pushd` and `popd`. A move
//! anywhere else (a loop, a function, a `case` branch, a list sent to the background, a pipeline,
//! a quoted script or a substitution), or anything else that changes directory (sourcing a
//! project script, `CDPATH`, `env -C`, `make -C`, `git -C`), is [`Move::Lost`]: what follows it
//! can't be placed, so the job always runs.
//!
//! It reads only text that can't decide a skip: a script whose raw text can't change directory
//! ([`super::guard`]) and a step's other strings. A script that may is read by [`super::strict`].

use super::shell::{HERE_DOC, SEPARATORS, UNREADABLE};
use once_cell::sync::Lazy;
use regex::Regex;

/// What a script does that decides where it is, in order: its moves between directories, the
/// other commands between them (which may succeed or fail), and the lists and `if`s that decide
/// which commands run.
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
    /// Any other command: it may succeed or fail, and doesn't move
    Command,
    /// `exit` or `return`: the script stops there
    Exit,
    /// `set -e` (true) or `set +e` (false): whether a failing command stops the script
    Errexit(bool),
    /// `&&` before the next command: it runs only where the last one succeeded
    And,
    /// `||` before the next command: it runs only where the last one failed
    Or,
    /// The end of a list (`;`, a newline, `&`)
    End,
    /// `if`, then its condition
    If,
    /// `then`: the condition ends and its branch starts
    Then,
    /// `elif`: the branch ends and the next condition starts
    Elif,
    /// `else`: the branch ends and the last one starts
    Else,
    /// `fi`
    Fi,
    /// A subshell starts: where it ends, the script is back where it was here
    Open,
    /// The subshell ends
    Close,
    /// A change of directory cigen doesn't follow, as written: what follows it can't be placed
    Lost(String),
    /// What cigen can't read, described (a quote that never closes, a function): what follows it
    /// can't be placed
    Unreadable(String),
}

impl Move {
    /// Whether this moves the script between directories.
    pub(in crate::inputs) fn changes_directory(&self) -> bool {
        matches!(self, Self::Cd(_) | Self::Push(_) | Self::Pop | Self::Back)
    }
}

/// The shell a script runs in: whether a backslash separates paths (PowerShell, cmd),
/// whether a failing command stops it (`errexit`, as GitHub's `bash -e` and `sh -e` and
/// CircleCI's `bash -eo pipefail` do).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::inputs) struct Shell {
    pub windows: bool,
    pub errexit: bool,
    /// Every command of a pipeline runs in a subshell (bash and sh); false for zsh and
    /// PowerShell, where the last one runs in this shell, and when cigen can't tell
    pub subshell_pipes: bool,
}

/// What a script is inside at some word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Block {
    If,
    Subshell,
    /// A loop, `case`, `{ }` group or function body: a move inside isn't followed.
    Other,
    /// `case … esac`, where a `(` or `)` marks a pattern
    Case,
}

/// Words that come before a command without ending its command position.
const PREFIXES: &[&str] = &["!", "time", "builtin", "command", "exec"];

/// A word that holds a command changing directory: a `cd` inside a quoted script (`bash -c
/// 'cd a && …'`), a substitution (`$(cd a && pwd)`) or an alias (`alias go='cd tools'`), which
/// cigen doesn't look into.
pub(super) static CHANGES_DIRECTORY: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?i)(?:^|[\s;&|(`'"{=])(?:cd|pushd|popd|chdir|set-location|push-location|pop-location|sl)(?:$|[\s;&|)`'"}])"#,
    )
    .expect("a valid regex")
});

/// A redirection word (`>`, `2>&1`, `>/dev/null`): the operator and anything attached to it.
static REDIRECTION: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[0-9]*(?:>>?|<<?|&>>?|>&|<&)(.*)$").expect("a valid regex"));

/// The moves in `tokens` (from [`super::shell_tokens`]), in order, as a shell that reads
/// backslashes as separators (`windows`) or not runs them.
pub(in crate::inputs) fn cd_moves(tokens: &[String], windows: bool) -> Vec<Move> {
    let mut moves = read_moves(tokens, windows);
    // Nothing after a move cigen can't follow matters: where the script is is unknown.
    if let Some(at) = moves
        .iter()
        .position(|step| matches!(step, Move::Lost(_) | Move::Unreadable(_)))
    {
        moves.truncate(at + 1);
    } else if moves.last().is_some_and(|step| *step != Move::End) {
        moves.push(Move::End);
    }
    moves
}

fn read_moves(tokens: &[String], windows: bool) -> Vec<Move> {
    let mut moves = Vec::new();
    let mut blocks: Vec<Block> = Vec::new();
    let mut command_position = true;
    // The first function the script defines, once it has
    let mut function: Option<String> = None;
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index].as_str();
        if let Some(why) = token.strip_prefix(UNREADABLE) {
            moves.push(Move::Unreadable(why.to_string()));
            return moves;
        }
        // A here-doc's body is data for a command, unless it may change directory.
        if let Some(body) = token.strip_prefix(HERE_DOC) {
            if CHANGES_DIRECTORY.is_match(body) {
                moves.push(Move::Unreadable(
                    "a here-doc that mentions `cd`".to_string(),
                ));
                return moves;
            }
            index += 1;
            continue;
        }
        let in_case = blocks.last() == Some(&Block::Case);
        if SEPARATORS.contains(&token) {
            match token {
                "(" | ")" if in_case => {}
                "(" => {
                    blocks.push(Block::Subshell);
                    moves.push(Move::Open);
                }
                ")" => match blocks.pop() {
                    Some(Block::Subshell) => moves.push(Move::Close),
                    Some(Block::Other) => moves.push(Move::Command),
                    _ => moves.push(Move::Lost(")".to_string())),
                },
                "&&" => moves.push(Move::And),
                "||" => moves.push(Move::Or),
                ";" | "&" => moves.push(Move::End),
                _ => {}
            }
            command_position = token != ")" || in_case;
            index += 1;
            continue;
        }
        let name = if windows {
            token.to_ascii_lowercase()
        } else {
            token.to_string()
        };
        if !command_position {
            if CHANGES_DIRECTORY.is_match(token) || token.starts_with("CDPATH=") {
                moves.push(Move::Lost(token.to_string()));
            }
            index += 1;
            continue;
        }
        // A function definition: `name() …` or `function name …`. Its body may be any compound
        // command, run any number of times, and cigen doesn't find where it ends: any move after
        // the definition may be in it, so none is followed.
        if tokens.get(index + 1).map(String::as_str) == Some("(")
            && tokens.get(index + 2).map(String::as_str) == Some(")")
        {
            function = Some(format!("{token}()"));
            index += 3;
            continue;
        }
        if name == "function" {
            let defined = tokens.get(index + 1).map_or("", String::as_str);
            function = Some(format!("function {defined}"));
            index += 2;
            continue;
        }
        let in_if = blocks.last() == Some(&Block::If);
        match name.as_str() {
            "if" => {
                blocks.push(Block::If);
                moves.push(Move::If);
            }
            "then" if in_if => moves.push(Move::Then),
            "elif" if in_if => moves.push(Move::Elif),
            "else" if in_if => moves.push(Move::Else),
            "fi" if in_if => {
                blocks.pop();
                moves.push(Move::Fi);
                command_position = false;
            }
            "for" | "while" | "until" | "select" => blocks.push(Block::Other),
            "case" => blocks.push(Block::Case),
            "{" => blocks.push(Block::Other),
            "done" | "esac" | "}" if matches!(blocks.last(), Some(Block::Other | Block::Case)) => {
                blocks.pop();
                moves.push(Move::Command);
                command_position = false;
            }
            "then" | "elif" | "else" | "fi" | "done" | "esac" | "}" => {
                moves.push(Move::Lost(token.to_string()));
                return moves;
            }
            "do" | "in" => {}
            "exit" | "return" => {
                moves.push(Move::Exit);
                index = command_end(tokens, index);
                command_position = false;
                continue;
            }
            name if PREFIXES.contains(&name) || is_assignment(token) => {
                if CHANGES_DIRECTORY.is_match(token) || token.starts_with("CDPATH=") {
                    moves.push(Move::Lost(token.to_string()));
                }
            }
            _ => {
                let end = command_end(tokens, index);
                let args = &tokens[index + 1..end];
                let written = || tokens[index..end].join(" ");
                let is_move = matches!(name.as_str(), "cd" | "pushd" | "popd")
                    || (windows && name == "chdir");
                if let Some(errexit) = sets_errexit(&name, args) {
                    moves.push(Move::Errexit(errexit));
                } else if (name == "eval" && !args.is_empty())
                    || (!is_move && CHANGES_DIRECTORY.is_match(token))
                {
                    // `eval` runs its arguments as a script; a command word holding a `cd`
                    // (`$'cd tools'`) is one cigen doesn't read.
                    moves.push(Move::Lost(written()));
                } else if changes_directory_otherwise(&name, args) {
                    moves.push(Move::Lost(written()));
                } else if is_move {
                    let followed = blocks
                        .iter()
                        .all(|block| matches!(block, Block::If | Block::Subshell));
                    // A move in a pipeline or a list sent to the background doesn't last, and
                    // one after `!` has its success turned around.
                    let lasts = separator_before(tokens, index) != Some("|")
                        && tokens.get(end).map(String::as_str) != Some("|")
                        && !list_in_background(tokens, end)
                        && !tokens[..index].last().is_some_and(|word| word == "!");
                    match (directory_move(&name, args, windows), &function) {
                        (_, Some(defined)) => {
                            moves.push(Move::Unreadable(format!(
                                "`{}` after a function (`{defined}`), which may run it",
                                written()
                            )));
                        }
                        (Some(step), None) if followed && lasts => moves.push(step),
                        _ => moves.push(Move::Lost(written())),
                    }
                } else {
                    moves.push(Move::Command);
                }
                for arg in args {
                    if CHANGES_DIRECTORY.is_match(arg) || arg.starts_with("CDPATH=") {
                        moves.push(Move::Lost(arg.clone()));
                    }
                }
                index = end;
                command_position = false;
                continue;
            }
        }
        index += 1;
    }
    moves
}

mod commands;
pub(super) use commands::{changes_directory_otherwise, directory_move, sets_errexit};
use commands::{command_end, is_assignment, list_in_background, separator_before};

#[cfg(test)]
mod tests;
