//! Every step's script is placed only if this small grammar reads all of it. It reads plain
//! commands and words, simple quotes, `;`, `&`, `&&`, `||`, newlines, comments, pipes of
//! commands that don't move, `if … fi`, subshells, redirections, `set -e` and `exit`, and `cd`,
//! `pushd` and `popd` with literal arguments; and loops, `case`, `{ }` groups and functions that
//! don't move (see `compound`). Anything else is an error, so whatever the grammar can't read
//! costs a run, never a skip.

mod built;
mod checks;
mod compound;
mod env_files;
mod expansions;
mod exports;
mod git;
mod lex;
mod path_var;
mod programs;
mod targets;
mod unwrap;
mod wrappers;
mod writers;
mod written;

use super::Rules;
use super::moves::{
    CHANGES_DIRECTORY, Move, changes_directory_otherwise, directory_move, sets_errexit,
};
use lex::{Kind, Token};
use std::collections::BTreeSet;

pub(in crate::inputs) use wrappers::exported_safe as wrapper_safe;

/// The moves of `text` (already [`super::guard::normalize`]d), ending with [`Move::End`], or
/// a single [`Move::Unreadable`] saying what the grammar doesn't read.
pub(in crate::inputs) fn strict_moves(text: &str, windows: bool, rules: &Rules) -> Vec<Move> {
    match read(text, windows, rules) {
        Ok((mut moves, _)) => {
            if moves.last().is_some_and(|step| *step != Move::End) {
                moves.push(Move::End);
            }
            moves
        }
        Err((what, at)) => vec![Move::Unreadable(format!(
            "{what} (`{}`)",
            numbered(text, at)
        ))],
    }
}

/// The program each command of `text` runs, its path and wrappers taken off (`sudo -E
/// /usr/bin/yarn` is `yarn`), one run from a path in the project kept as written
/// (`bin/rails`), and for a tool that runs another by name (`bundle exec rubocop`, `npx
/// eslint`) that one too; None when the grammar doesn't read the text. A function the step
/// defines isn't one: its body's commands are.
pub(in crate::inputs) fn strict_programs(
    text: &str,
    windows: bool,
    rules: &Rules,
) -> Option<BTreeSet<Vec<String>>> {
    read(text, windows, rules)
        .ok()
        .map(|(_, programs)| programs)
}

/// The line of `text` holding byte `at`, with each template `guard::normalize` read as a
/// variable numbered in the order the step holds them (`<<#2>>`), for
/// [`crate::inputs::paths::templates_restored`] to put the original back.
fn numbered(text: &str, at: usize) -> String {
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |index| index + 1);
    let mut index = text[..start].matches(TEMPLATE).count();
    let mut line = line_at(text, at);
    while let Some(found) = line.find(TEMPLATE) {
        line.replace_range(found..found + TEMPLATE.len(), &format!("<<#{index}>>"));
        index += 1;
    }
    line
}

/// What `guard::normalize` puts in for a template.
const TEMPLATE: &str = "${CIGEN_TEMPLATE}";

/// The line of `text` holding byte `at`, its blanks collapsed, cut short past 60 characters.
fn line_at(text: &str, at: usize) -> String {
    const LONGEST: usize = 60;
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |index| index + 1);
    let end = text[at..].find('\n').map_or(text.len(), |index| at + index);
    let line = text[start..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if line.chars().count() > LONGEST {
        let cut: String = line.chars().take(LONGEST).collect();
        format!("{}…", cut.trim_end())
    } else {
        line
    }
}

/// What an `if` is reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Condition,
    Branch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    If(Stage),
    Subshell,
}

type Refusal = (&'static str, usize);

fn read(
    text: &str,
    windows: bool,
    rules: &Rules,
) -> Result<(Vec<Move>, BTreeSet<Vec<String>>), Refusal> {
    let tokens = lex::tokens(text, windows)?;
    if windows {
        single_plain_command(&tokens)?;
    }
    let mut parser = Parser {
        tokens,
        index: 0,
        moves: Vec::new(),
        frames: Vec::new(),
        windows,
        rules,
        written: Vec::new(),
        unseen_write: None,
        functions: Vec::new(),
        path_values: Vec::new(),
        background: false,
        exported: Vec::new(),
        programs: BTreeSet::new(),
    };
    parser.list()?;
    if parser.index < parser.tokens.len() {
        return Err(("a keyword or `)` out of place", parser.at()));
    }
    Ok((parser.moves, parser.programs))
}

/// PowerShell and cmd have call and dot-source operators (`& (…)`, `. ./x.ps1`), script blocks
/// and methods that change directory (`$ExecutionContext.SessionState.Path.SetLocation`) this
/// grammar can't read, so their scripts are placed only when they're one plain command: literal
/// words on one line, with no operators, redirections or expansions.
fn single_plain_command(tokens: &[Token]) -> Result<(), Refusal> {
    let mut lines = 0;
    let mut in_line = false;
    for token in tokens {
        match &token.kind {
            Kind::Newline => in_line = false,
            Kind::Word(word) if word.literal && !word.expands => {
                if !in_line {
                    lines += 1;
                    in_line = true;
                }
                if lines > 1 {
                    return Err((
                        "a PowerShell or cmd script of more than one command",
                        token.at,
                    ));
                }
            }
            _ => return Err(("a PowerShell or cmd script cigen can't read", token.at)),
        }
    }
    Ok(())
}

struct Parser<'a> {
    tokens: Vec<Token>,
    index: usize,
    moves: Vec<Move>,
    frames: Vec<Frame>,
    windows: bool,
    rules: &'a Rules,
    /// Files the step wrote, by name (`written`)
    written: Vec<String>,
    /// A write cigen can't follow (`written`): to a target it can't see, or to a file a program
    /// reads without being told. After one, only a command that runs nothing may follow.
    unseen_write: Option<&'static str>,
    /// Functions the step defines, with how much it had written by then (`written`'s length,
    /// `unseen_write`): one called after a later write may run what it wrote.
    functions: Vec<(String, usize, Option<&'static str>)>,
    /// Variables the step set, unexported, to a file that may be in the checkout (`exports`):
    /// exporting one later is refused.
    path_values: Vec<String>,
    /// A command was sent to the background (`&`) and no `wait` came after: it may still be
    /// running, so a write now may come before what it runs.
    background: bool,
    /// Variables `export NAME` handed on before the step set them: a later `NAME=…` reaches
    /// every program after it.
    exported: Vec<String>,
    /// The program each command runs (`writers::record_writes`), for [`strict_programs`].
    programs: BTreeSet<Vec<String>>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Kind> {
        self.tokens.get(self.index).map(|token| &token.kind)
    }

    fn at(&self) -> usize {
        self.tokens
            .get(self.index)
            .map_or(usize::MAX, |token| token.at)
    }

    /// A keyword at the current token, if it's an unquoted word.
    fn keyword(&self) -> Option<&str> {
        match self.peek() {
            Some(Kind::Word(word)) if word.literal => Some(word.text.as_str()),
            _ => None,
        }
    }

    fn skip_newlines(&mut self) {
        while self.peek() == Some(&Kind::Newline) {
            self.index += 1;
        }
    }

    /// Commands joined by `&&`, `||` and separators, until the end, a `)` or a keyword that
    /// closes the frame around it.
    fn list(&mut self) -> Result<(), Refusal> {
        loop {
            self.skip_newlines();
            if self.at_close() {
                return Ok(());
            }
            let start = self.moves.len();
            let at = self.at();
            self.and_or()?;
            match self.peek() {
                None => return Ok(()),
                Some(Kind::Op(";") | Kind::Newline) => {
                    self.index += 1;
                    self.moves.push(Move::End);
                }
                // Sent to the background, it runs in a subshell: it may not move or exit.
                Some(Kind::Op("&")) => {
                    if self.moves[start..]
                        .iter()
                        .any(|step| !matches!(step, Move::Command | Move::And | Move::Or))
                    {
                        return Err(("a move or `exit` sent to the background", at));
                    }
                    self.index += 1;
                    self.moves.push(Move::End);
                    self.background = true;
                }
                _ if self.at_close() => return Ok(()),
                _ => return Err(("a command cigen can't read", self.at())),
            }
        }
    }

    /// The end of the text, or what closes the construct around a list: `)`, `}`, `;;`, or a
    /// keyword (`then`, `fi`, `do`, `done`, `esac`, …).
    fn at_close(&self) -> bool {
        matches!(self.peek(), None | Some(Kind::Op(")" | "}" | ";;")))
            || matches!(
                self.keyword(),
                Some("then" | "elif" | "else" | "fi" | "do" | "done" | "esac")
            )
    }

    /// Pipelines joined by `&&` and `||`.
    fn and_or(&mut self) -> Result<(), Refusal> {
        self.pipeline()?;
        while let Some(Kind::Op(operator @ ("&&" | "||"))) = self.peek() {
            self.moves.push(if *operator == "&&" {
                Move::And
            } else {
                Move::Or
            });
            self.index += 1;
            self.skip_newlines();
            self.pipeline()?;
        }
        Ok(())
    }

    /// One command, or commands joined by `|`, none of which may move, set `errexit` or exit.
    fn pipeline(&mut self) -> Result<(), Refusal> {
        if self.peek() == Some(&Kind::Op("!")) {
            self.index += 1;
            self.command(Context::Negated)?;
            return self.rest_of_pipeline();
        }
        self.command(Context::Free)?;
        self.rest_of_pipeline()
    }

    fn rest_of_pipeline(&mut self) -> Result<(), Refusal> {
        if self.peek() != Some(&Kind::Op("|")) {
            return Ok(());
        }
        if self.moves.last() != Some(&Move::Command) {
            return Err(("a pipe beside a move", self.at()));
        }
        while self.peek() == Some(&Kind::Op("|")) {
            self.index += 1;
            self.skip_newlines();
            let at = self.at();
            let before = self.moves.len();
            self.command(Context::Piped)?;
            if self.moves.len() != before + 1 || self.moves.pop() != Some(Move::Command) {
                return Err(("a pipe beside a move", at));
            }
        }
        Ok(())
    }
}

mod command;
use command::Context;
#[cfg(test)]
mod tests;
