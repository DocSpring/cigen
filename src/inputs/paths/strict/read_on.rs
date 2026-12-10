//! Reading on past a refusal. Trust covers only what cigen can't follow, so what it can read of a
//! refused step, after the refusal as well as before it (a file written by name, a link made),
//! is carried to later steps (#626 review). The step stays refused: reading on only adds to what
//! it leaves, and the moves it reads are thrown away.

use super::lex::{Kind, Token};
use super::{Carried, Parser, Refusal, Rules};

/// The tokens of `text`, and the refusal of a runner that may be Windows for more than one plain
/// command. When the text can't be split into tokens at all, its lines are read one at a time
/// for what they leave (`read_lines`) before the refusal returns.
pub(super) fn tokens(
    text: &str,
    windows: bool,
    rules: &Rules,
    outside: &mut Carried,
) -> Result<(Vec<Token>, Option<Refusal>), Refusal> {
    let tokens = super::lex::tokens(text, windows).inspect_err(|_| {
        read_lines(text, windows, rules, outside);
    })?;
    let single = match windows {
        true => super::windows::single_plain_command(&tokens).err(),
        false => None,
    };
    Ok((tokens, single))
}

impl Parser<'_> {
    /// Reads every command after the refusal that stopped [`Parser::list`], one list item at a
    /// time from the next separator, for what it writes and links. What it refuses is skipped.
    /// `refused` says a command was refused where the parser stands, so reading resumes after
    /// it; otherwise it starts from the first token.
    pub(super) fn read_on(&mut self, refused: bool) {
        let mut from = if refused { self.index } else { 0 };
        let mut skip = refused;
        while from < self.tokens.len() {
            self.index = from;
            self.frames.clear();
            if skip {
                self.skip_to_next_item();
            }
            skip = true;
            if self.index >= self.tokens.len() {
                return;
            }
            let start = self.index;
            let _ = self.list();
            // Always onwards, whether the list ended, was refused or stopped at a closer.
            from = self.index.max(start + 1);
            if self.index >= self.tokens.len() {
                return;
            }
        }
    }

    /// Moves past the next separator of commands (`;`, `&&`, `||`, `|`, `&`, a newline) or a
    /// keyword or brace that opens or closes a construct, to where a command may start.
    fn skip_to_next_item(&mut self) {
        while let Some(token) = self.tokens.get(self.index) {
            self.index += 1;
            let separates = match &token.kind {
                Kind::Op(op) => matches!(
                    *op,
                    ";" | ";;" | "&&" | "||" | "|" | "&" | "(" | ")" | "!" | "{" | "}"
                ),
                Kind::Newline => true,
                Kind::Word(word) => matches!(
                    word.text.as_str(),
                    "then"
                        | "do"
                        | "else"
                        | "elif"
                        | "fi"
                        | "done"
                        | "esac"
                        | "if"
                        | "while"
                        | "until"
                ),
                Kind::Redirect(_) => false,
            };
            if separates {
                return;
            }
        }
    }
}

/// What the lines of `text` leave for later steps, read one at a time, when the whole text can't
/// be read at all (a here-doc, a carriage return): each line that reads adds to `outside`. A
/// here-doc's body may read as commands too, which can only add to what is carried.
pub(super) fn read_lines(text: &str, windows: bool, rules: &Rules, outside: &mut Carried) {
    if !text.contains('\n') {
        return;
    }
    for line in text.lines() {
        let _ = super::read(line, windows, rules, outside);
    }
}
