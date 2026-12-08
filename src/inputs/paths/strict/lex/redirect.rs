//! Redirections in a strict script.

use super::{Kind, Lexer, Redirect, Token, Word};

impl Lexer<'_> {
    /// A redirection: its operator, then its target word unless the operator names a
    /// descriptor (`>&2`). Here-docs, here-strings and process substitutions are refused: where
    /// a here-doc's body ends is something bash and a reader disagree on.
    pub(super) fn redirect(&mut self, at: usize) -> Result<Option<Token>, (&'static str, usize)> {
        let rest = self.rest();
        if rest.starts_with("<<<") {
            return Err(("a here-string", at));
        }
        if rest.starts_with("<<") {
            return Err(("a here-doc", at));
        }
        if rest.starts_with("<(") || rest.starts_with(">(") {
            return Err(("a process substitution", at));
        }
        let operator = ["&>>", "&>", ">>", ">&", "<&", ">|", "<>", ">", "<"]
            .into_iter()
            .find(|operator| rest.starts_with(operator))
            .expect("a redirection operator");
        self.index += operator.chars().count();
        let descriptor = self.peek(0).is_some_and(|c| c.is_ascii_digit() || c == '-')
            && self
                .peek(1)
                .is_none_or(|c| c.is_whitespace() || ";&|()".contains(c));
        let mut target = Word {
            text: String::new(),
            literal: true,
            expands: false,
            assignment: false,
            split: false,
            expansions: Vec::new(),
            globs: false,
        };
        if operator.ends_with('&') && descriptor {
            self.index += 1;
        } else {
            while matches!(self.peek(0), Some(' ' | '\t')) {
                self.index += 1;
            }
            match self.peek(0) {
                Some(c) if !c.is_whitespace() && !";&|()<>".contains(c) => {
                    if let Kind::Word(word) = self.word(self.at())?.kind {
                        target = word;
                    }
                }
                _ => return Err(("a redirection with no target", at)),
            }
        }
        Ok(Some(Token {
            kind: Kind::Redirect(Redirect {
                target,
                reads: operator == "<" || operator == "<>",
                writes: !matches!(operator, "<" | "<&"),
            }),
            at,
        }))
    }
}
