//! A brace group of literal alternatives (`--exclude={"*.br","*.gz"}`), which bash expands into
//! one word per alternative before anything else: the text before and after the braces joined to
//! each. Only literal text is read: characters a literal word holds, `*` and `?`, and quoted text
//! without `$`, a backtick or a backslash. A group without a comma, a nested group, a sequence
//! (`{1..3}`) and anything else stay refused.

use super::{Lexer, literal_char};
use crate::inputs::paths::strict::why::Why;

/// One alternative: its text, quotes removed, and whether it holds a `*` or `?` outside quotes.
pub(super) struct Alternative {
    pub text: String,
    pub glob: bool,
}

const REFUSED: Why = Why::BraceNotLiteral;

impl Lexer<'_> {
    /// The alternatives of the brace group that starts at the lexer's `{`, which it reads to its
    /// `}`.
    pub(super) fn brace(&mut self) -> Result<Vec<Alternative>, (Why, usize)> {
        let start = self.at();
        self.index += 1;
        let empty = || Alternative {
            text: String::new(),
            glob: false,
        };
        let mut alternatives = vec![empty()];
        loop {
            let Some(c) = self.peek(0) else {
                return Err((REFUSED, start));
            };
            let current = alternatives.last_mut().expect("one alternative at least");
            match c {
                '}' => {
                    self.index += 1;
                    break;
                }
                ',' => {
                    alternatives.push(empty());
                    self.index += 1;
                }
                '*' | '?' => {
                    current.glob = true;
                    current.text.push(c);
                    self.index += 1;
                }
                // `..` makes a sequence (`{1..3}`, `{a..z}`).
                '.' if self.peek(1) == Some('.') => return Err((REFUSED, start)),
                c if literal_char(c) => {
                    current.text.push(c);
                    self.index += 1;
                }
                '\'' | '"' => {
                    self.index += 1;
                    loop {
                        match self.peek(0) {
                            None => return Err((Why::QuoteNeverCloses, start)),
                            Some(q) if q == c => break,
                            Some('$' | '`' | '\\') => return Err((REFUSED, start)),
                            Some(inner) => current.text.push(inner),
                        }
                        self.index += 1;
                    }
                    self.index += 1;
                }
                _ => return Err((REFUSED, start)),
            }
        }
        if alternatives.len() < 2 {
            return Err((REFUSED, start));
        }
        Ok(alternatives)
    }
}
