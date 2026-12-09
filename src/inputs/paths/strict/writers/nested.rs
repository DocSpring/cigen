//! Text another shell runs, read by the same grammar with the step's state.

use super::super::why::Why;
use super::super::{Parser, Refusal};

impl Parser<'_> {
    /// Reads text another shell runs (`sh -c`'s, a command substitution's) with this grammar, as a
    /// script of its own that starts from the step's state: what the step wrote, its functions,
    /// whether something runs in the background. Every rule of the step applies to it, so a
    /// spelling the step refuses (`\\cp`, `c"p"`, a leading redirection, a function) is refused
    /// there too. What it writes, the step has written. A refusal there is the step's, at `at`.
    /// The functions it defines stay there: it runs in a subshell or another shell.
    pub(in crate::inputs::paths::strict) fn record_text(
        &mut self,
        script: &str,
        at: usize,
    ) -> Result<(), Refusal> {
        let tokens =
            super::super::lex::tokens(script, self.windows).map_err(|(why, _)| (why, at))?;
        let mut nested = Parser {
            tokens,
            index: 0,
            moves: Vec::new(),
            frames: Vec::new(),
            windows: self.windows,
            rules: self.rules,
            written: std::mem::take(&mut self.written),
            carried: std::mem::take(&mut self.carried),
            vouched: self.vouched,
            restored: self.restored,
            outside: std::mem::take(&mut self.outside),
            listed: std::mem::take(&mut self.listed),
            unseen_write: self.unseen_write,
            functions: self.functions.clone(),
            path_values: std::mem::take(&mut self.path_values),
            background: self.background,
            exported: std::mem::take(&mut self.exported),
            printed: None,
            piped: None,
        };
        let read = nested.list().and_then(|()| {
            if nested.index < nested.tokens.len() {
                Err((Why::OutOfPlace, nested.at()))
            } else {
                Ok(())
            }
        });
        self.written = nested.written;
        self.carried = nested.carried;
        self.outside = nested.outside;
        self.listed = nested.listed;
        self.unseen_write = nested.unseen_write;
        self.path_values = nested.path_values;
        self.exported = nested.exported;
        self.background |= nested.background;
        read.map_err(|(why, _)| (why, at))
    }
}
