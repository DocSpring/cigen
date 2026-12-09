//! A subshell: `( list )`, which runs in a copy of the shell, so its moves don't last.

use super::command::Context;
use super::{Frame, Kind, Move, Parser, Refusal};
use crate::inputs::paths::strict::why::Why;

impl Parser<'_> {
    /// A subshell at the `(`, in `context`, and its redirections.
    pub(super) fn subshell(&mut self, context: Context, at: usize) -> Result<(), Refusal> {
        // A pipe hands a subshell text any command in it may run. After `!`, errexit is off
        // inside it, so a move that fails leaves the next command elsewhere: only a subshell
        // that never moves may stand there (`if ! (bin/rails runner x); then …`).
        if matches!(context, Context::Piped { .. }) {
            return Err((Why::SubshellInPipe, at));
        }
        let start = self.moves.len();
        self.index += 1;
        self.moves.push(Move::Open);
        self.frames.push(Frame::Subshell);
        self.list()?;
        if self.peek() != Some(&Kind::Op(")")) {
            return Err((Why::SubshellNeverEnds, self.at()));
        }
        self.index += 1;
        self.frames.pop();
        self.moves.push(Move::Close);
        let moves = |step: &Move| {
            step.changes_directory() || matches!(step, Move::Lost(_) | Move::Unreadable(_))
        };
        if context == Context::Negated && self.moves[start..].iter().any(moves) {
            return Err((Why::SubshellInPipe, at));
        }
        self.redirections()
    }
}
