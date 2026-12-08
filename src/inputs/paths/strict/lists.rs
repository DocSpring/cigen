//! Lists, `&&` and `||`, and pipelines: what joins a step's commands.

use super::command::Context;
use super::lex::Kind;
use super::{Move, Parser, Refusal};
use crate::inputs::paths::strict::why::Why;

impl Parser<'_> {
    /// Commands joined by `&&`, `||` and separators, until the end, a `)` or a keyword that
    /// closes the frame around it.
    pub(super) fn list(&mut self) -> Result<(), Refusal> {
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
                        return Err((Why::MoveInBackground, at));
                    }
                    self.index += 1;
                    self.moves.push(Move::End);
                    self.background = true;
                }
                _ if self.at_close() => return Ok(()),
                _ => return Err((Why::Command, self.at())),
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
            return Err((Why::PipeBesideMove, self.at()));
        }
        while self.peek() == Some(&Kind::Op("|")) {
            // What the command before this `|` printed, if it printed only text cigen saw.
            let bar = self.index;
            self.piped = (self.printed.take())
                .filter(|(end, _)| *end == bar)
                .map(|(_, text)| text);
            self.index += 1;
            self.skip_newlines();
            let at = self.at();
            let before = self.moves.len();
            let read = self.command(Context::Piped);
            self.piped = None;
            read?;
            if self.moves.len() != before + 1 || self.moves.pop() != Some(Move::Command) {
                return Err((Why::PipeBesideMove, at));
            }
        }
        Ok(())
    }
}
