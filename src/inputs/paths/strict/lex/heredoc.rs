//! Here-docs: `<<` or `<<-`, a delimiter word, and a body from the next line to the first line
//! exactly equal to the delimiter (`<<-` strips the leading tabs of each line first). The body
//! is data for the command reading it, so it's skipped, once it's shown to hold nothing that
//! runs here: a body that names a move (`cd`, `eval`, `source`, …) is refused, and so, with an
//! unquoted delimiter, is one with a substitution or an assignment the shell expands. Whether
//! the command reading it is a shell is the command's check (`command.rs`).

use super::{Kind, Lexer, Token};
use crate::inputs::paths::guard::names_a_move;
use once_cell::sync::Lazy;
use regex::Regex;

/// A here-doc whose body starts after the next newline.
pub(super) struct Pending {
    delimiter: String,
    strip_tabs: bool,
    /// The delimiter was quoted, so the body isn't expanded
    quoted: bool,
    pub at: usize,
}

/// What an unquoted body expands that can run a command or set a variable: a substitution
/// (`$( )`, `$(( ))`, a backtick) or `${NAME=…}` and `${NAME:=…}`.
static EXPANDS: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\$\(|`|\$\{[^}]*=").expect("a valid regex"));

impl Lexer<'_> {
    /// The here-doc at `at`: its operator and delimiter. Its body is read at the next newline.
    pub(super) fn here_doc(&mut self, at: usize) -> Result<Token, (&'static str, usize)> {
        if self.windows {
            return Err(("a here-doc", at));
        }
        let strip_tabs = self.rest().starts_with("<<-");
        self.index += if strip_tabs { 3 } else { 2 };
        while matches!(self.peek(0), Some(' ' | '\t')) {
            self.index += 1;
        }
        let start = self.at();
        match self.peek(0) {
            Some(c) if !c.is_whitespace() && !";&|()<>".contains(c) => {}
            _ => return Err(("a here-doc with no delimiter", at)),
        }
        let Kind::Word(word) = self.word(start)?.kind else {
            return Err(("a here-doc with no delimiter", at));
        };
        if word.expands || word.text.is_empty() {
            return Err(("a here-doc delimiter cigen can't read", at));
        }
        let written = &self.text[start..self.at()];
        self.pending.push(Pending {
            delimiter: word.text,
            strip_tabs,
            quoted: written.contains(['\'', '"']),
            at,
        });
        Ok(Token {
            kind: Kind::HereDoc,
            at,
        })
    }

    /// After a newline: the bodies of the here-docs started on the line before, in order.
    pub(super) fn bodies(&mut self) -> Result<(), (&'static str, usize)> {
        for doc in std::mem::take(&mut self.pending) {
            let mut body = String::new();
            loop {
                let start = self.at();
                if start >= self.text.len() {
                    return Err(("a here-doc that never ends", doc.at));
                }
                let end = self.text[start..]
                    .find('\n')
                    .map_or(self.text.len(), |index| start + index);
                let line = &self.text[start..end];
                while self.at() < end {
                    self.index += 1;
                }
                // Past the newline, if there is one.
                if self.peek(0) == Some('\n') {
                    self.index += 1;
                }
                let compared = if doc.strip_tabs {
                    line.trim_start_matches('\t')
                } else {
                    line
                };
                if compared == doc.delimiter {
                    break;
                }
                body.push_str(line);
                body.push('\n');
            }
            if names_a_move(&body) {
                return Err(("a here-doc holding a change of directory", doc.at));
            }
            if !doc.quoted && EXPANDS.is_match(&body) {
                return Err(("a substitution or assignment in a here-doc", doc.at));
            }
        }
        Ok(())
    }
}
