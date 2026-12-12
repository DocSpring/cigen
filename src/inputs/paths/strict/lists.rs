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
            self.maybe(Self::pipeline)?;
        }
        Ok(())
    }

    /// One command, or commands joined by `|`, none of which may move, set `errexit` or exit.
    fn pipeline(&mut self) -> Result<(), Refusal> {
        // A download in a group or a function's body feeds the pipeline around it too.
        let outer = std::mem::replace(&mut self.pipe_feeds, false);
        let read = self.pipeline_commands();
        self.pipe_feeds |= outer;
        read
    }

    fn pipeline_commands(&mut self) -> Result<(), Refusal> {
        if self.peek() == Some(&Kind::Op("!")) {
            self.index += 1;
            let start = self.index;
            self.command(Context::Negated)?;
            return self.rest_of_pipeline(start);
        }
        let start = self.index;
        self.command(Context::Free)?;
        self.rest_of_pipeline(start)
    }

    /// Whether `tokens[start..self.index]` is one simple command, `find` (the program: a function
    /// of that name is refused wherever it's defined) keeping inside where it starts (`deletes::confined_find`) and
    /// printing NUL-separated paths, so a `xargs -0 rm` after it deletes only there. A group,
    /// a redirection (`2>&1` would hand on its messages) or anything else isn't.
    fn confined_find_from(&self, start: usize) -> bool {
        let mut words = Vec::new();
        for token in &self.tokens[start..self.index.min(self.tokens.len())] {
            match &token.kind {
                Kind::Word(word) => words.push(word.clone()),
                _ => return false,
            }
        }
        words
            .first()
            .is_some_and(|word| word.literal && !word.assignment && word.text == "find")
            && super::deletes::confined_find(&words[1..])
            && super::deletes::prints_nul(&words[1..])
    }

    fn rest_of_pipeline(&mut self, mut start: usize) -> Result<(), Refusal> {
        if self.peek() != Some(&Kind::Op("|")) {
            return Ok(());
        }
        if self.moves.last() != Some(&Move::Command) {
            return Err((Why::PipeBesideMove, self.at()));
        }
        while self.peek() == Some(&Kind::Op("|")) {
            // What the command before this `|` printed, if it printed only text cigen saw.
            let bar = self.index;
            let after_find = self.confined_find_from(start);
            self.piped = (self.printed.take())
                .filter(|(end, _)| *end == bar)
                .map(|(_, text)| text);
            self.piped_seen = (self.seen_output.take())
                .filter(|(end, _)| *end == bar)
                .map(|(_, files)| files);
            self.after_bar = true;
            self.piped_checklist = self.checklist.take() == Some(bar);
            self.piped_download = self.downloaded.take() == Some(bar);
            self.index += 1;
            self.skip_newlines();
            let at = self.at();
            let before = self.moves.len();
            start = self.index;
            let read = self.command(Context::Piped { after_find });
            self.piped = None;
            self.piped_seen = None;
            self.after_bar = false;
            self.piped_checklist = false;
            self.piped_download = false;
            read?;
            if self.moves.len() != before + 1 || self.moves.pop() != Some(Move::Command) {
                return Err((Why::PipeBesideMove, at));
            }
            // A piped command runs where the pipeline's first one does.
            self.climbs_to(before, before - 1);
        }
        Ok(())
    }
}
