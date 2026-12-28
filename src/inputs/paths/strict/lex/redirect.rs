//! Redirections in a strict script.

use super::{Kind, Lexer, Redirect, Token, Word};
use crate::inputs::paths::strict::why::Why;

impl Lexer<'_> {
    /// A redirection: its operator, then its target word unless the operator names a
    /// descriptor (`>&2`). Here-docs, here-strings and process substitutions are refused: where
    /// a here-doc's body ends is something bash and a reader disagree on.
    pub(super) fn redirect(
        &mut self,
        at: usize,
        descriptor_number: Option<char>,
    ) -> Result<Option<Token>, (Why, usize)> {
        let rest = self.rest();
        if rest.starts_with("<<<") {
            return Err((Why::HereString, at));
        }
        if rest.starts_with("<<") {
            return Err((Why::HereDoc, at));
        }
        if rest.starts_with("<(") || rest.starts_with(">(") {
            return Err((Why::ProcessSubstitution, at));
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
            glob: false,
            braced: false,
            expansions: Vec::new(),
            quoted: Vec::new(),
            only_quoted: false,
            single_quoted: false,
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
                    // Bash refuses one that expands to several words ("ambiguous redirect").
                    if !self.pending.is_empty() {
                        return Err((Why::BraceInRedirection, at));
                    }
                }
                _ => return Err((Why::RedirectionTarget, at)),
            }
        }
        Ok(Some(Token {
            kind: Kind::Redirect(Redirect {
                target,
                reads: operator == "<" || operator == "<>",
                writes: !matches!(operator, "<" | "<&"),
                stdin: match descriptor_number {
                    Some(number) => number == '0',
                    None => operator.starts_with('<'),
                },
                truncates: matches!(operator, ">" | ">|" | "&>" | ">&") && !descriptor,
                stdout: match descriptor_number {
                    Some(number) => number == '1' && operator != "<" && operator != "<&",
                    None => operator.starts_with(['>', '&']),
                },
            }),
            at,
        }))
    }
}
