//! The third layer: a step whose raw text may change directory (see [`super::guard`]) is
//! placed only if this small grammar reads all of it. It reads plain commands and words, simple
//! quotes, `;`, `&&`, `||`, newlines, comments, pipes of commands that don't move, `if … fi`,
//! subshells, redirections of output, `set -e` and `exit`, and `cd`, `pushd` and `popd` with
//! literal arguments. Anything else is an error, so whatever the grammar can't read costs a
//! run, never a skip.

mod lex;

use super::Rules;
use super::moves::{
    CHANGES_DIRECTORY, Move, changes_directory_otherwise, directory_move, sets_errexit,
};
use lex::{Kind, Token};

/// Words that start a construct the grammar doesn't read.
const REFUSED: &[(&str, &str)] = &[
    ("for", "a loop"),
    ("while", "a loop"),
    ("until", "a loop"),
    ("select", "a loop"),
    ("do", "a loop"),
    ("done", "a loop"),
    ("case", "a `case`"),
    ("esac", "a `case`"),
    ("function", "a function"),
    ("coproc", "a coprocess"),
    ("[[", "a `[[ ]]` test"),
    ("eval", "`eval`"),
    ("source", "a sourced script"),
    (".", "a sourced script"),
    ("trap", "a `trap`"),
    ("alias", "an alias"),
    ("iex", "`Invoke-Expression`"),
    ("invoke-expression", "`Invoke-Expression`"),
    ("call", "a `call`"),
    ("command", "a command run through `command`"),
    ("builtin", "a command run through `builtin`"),
    ("exec", "`exec`"),
];

/// Variables that decide where a `cd`, `cd -`, `popd` or `~` goes: a word that sets or names
/// one (`CDPATH=…`, `export HOME`, `read CDPATH`, `declare -n ref=CDPATH`) is refused.
const DIRECTORY_VARIABLES: &[&str] = &["CDPATH", "OLDPWD", "DIRSTACK", "HOME", "PWD"];

/// The moves of `text` (already [`super::guard::normalize`]d), ending with [`Move::End`], or
/// a single [`Move::Unreadable`] saying what the grammar doesn't read.
/// With `subshell_pipes` (bash and sh, without `lastpipe`), a command piped into another runs
/// in a subshell, so its command word may expand.
pub(in crate::inputs) fn strict_moves(
    text: &str,
    windows: bool,
    subshell_pipes: bool,
    rules: &Rules,
) -> Vec<Move> {
    match read(text, windows, subshell_pipes, rules) {
        Ok(mut moves) => {
            if moves.last().is_some_and(|step| *step != Move::End) {
                moves.push(Move::End);
            }
            moves
        }
        Err((what, at)) => vec![Move::Unreadable(format!(
            "{what} beside a change of directory (`{}`)",
            line_at(text, at)
        ))],
    }
}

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
    subshell_pipes: bool,
    rules: &Rules,
) -> Result<Vec<Move>, Refusal> {
    let tokens = lex::tokens(text, windows)?;
    let mut parser = Parser {
        tokens,
        index: 0,
        moves: Vec::new(),
        frames: Vec::new(),
        windows,
        subshell_pipes,
        rules,
    };
    parser.list()?;
    if parser.index < parser.tokens.len() {
        return Err(("a keyword or `)` out of place", parser.at()));
    }
    Ok(parser.moves)
}

struct Parser<'a> {
    tokens: Vec<Token>,
    index: usize,
    moves: Vec<Move>,
    frames: Vec<Frame>,
    windows: bool,
    subshell_pipes: bool,
    rules: &'a Rules,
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
            match self.peek() {
                None => return Ok(()),
                Some(Kind::Op(")")) => return Ok(()),
                _ => {}
            }
            if matches!(self.keyword(), Some("then" | "elif" | "else" | "fi")) {
                return Ok(());
            }
            self.and_or()?;
            match self.peek() {
                None => return Ok(()),
                Some(Kind::Op(";") | Kind::Newline) => {
                    self.index += 1;
                    self.moves.push(Move::End);
                }
                Some(Kind::Op(")")) => return Ok(()),
                _ => return Err(("a command cigen can't read", self.at())),
            }
        }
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
