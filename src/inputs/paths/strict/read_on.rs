//! Reading on past a refusal. Trust covers only what cigen can't follow, so what it can read of a
//! refused step, after the refusal as well as before it (a file written by name, a link made),
//! is carried to later steps (#626 review). The step stays refused: reading on only adds to what
//! it leaves, and the moves it reads are thrown away.

use super::lex::Token;
use super::why::Why;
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
    /// it; otherwise it starts from the first token. Returns the first refusal there that says
    /// the step runs a file cigen never saw (`sh gen.sh` after `dd of=gen.sh`), if any.
    pub(super) fn read_on(&mut self, refused: bool) -> Option<Refusal> {
        let mut unseen = None;
        if refused {
            self.record_alone();
        }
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
                return unseen;
            }
            let start = self.index;
            if let Err(refusal) = self.list() {
                let runs = [
                    Why::RunsWritten,
                    Why::RunsTemporary,
                    Why::NamesRestored,
                    Why::PipeRuns,
                ];
                if unseen.is_none() && runs.contains(&refusal.0) {
                    unseen = Some(refusal);
                }
                self.record_alone();
            }
            // Always onwards, whether the list ended, was refused or stopped at a closer.
            from = self.index.max(start + 1);
            if self.index >= self.tokens.len() {
                return unseen;
            }
        }
        unseen
    }

    /// Moves past the next separator of commands (`;`, `&&`, `||`, `|`, `&`, a newline) or a
    /// keyword or brace that opens or closes a construct, to where a command may start.
    fn skip_to_next_item(&mut self) {
        while let Some(token) = self.tokens.get(self.index) {
            self.index += 1;
            if super::alone::separates(&token.kind) {
                return;
            }
        }
    }
}

/// What the lines of `text` leave for later steps, when the whole text can't be split into
/// tokens (a here-doc, a carriage return, a here-string): each line that can is read, and each
/// other line is cut at its command separators, outside quotes, and each piece that can is read.
/// A here-doc's body may read as commands too, which can only add to what is carried.
pub(super) fn read_lines(text: &str, windows: bool, rules: &Rules, outside: &mut Carried) {
    for line in text.lines() {
        if super::lex::tokens(line, windows).is_ok() {
            let _ = super::read(line, windows, rules, outside);
            continue;
        }
        for piece in pieces(line) {
            if super::lex::tokens(piece, windows).is_ok() {
                let _ = super::read(piece, windows, rules, outside);
            }
        }
    }
}

/// `line` cut at `;`, `&&`, `||`, `|`, `|&` and `&` outside quotes (`'…'`, `"…"`, `$'…'`).
fn pieces(line: &str) -> Vec<&str> {
    let bytes = line.as_bytes();
    let (mut pieces, mut start, mut index) = (Vec::new(), 0, 0);
    let mut quote: Option<&[u8]> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Some(b"'") if byte == b'\'' => quote = None,
            Some(b"$'") | Some(b"\"") if byte == b'\\' => index += 1,
            Some(b"$'") if byte == b'\'' => quote = None,
            Some(b"\"") if byte == b'"' => quote = None,
            Some(_) => {}
            None if byte == b'\\' => index += 1,
            None if byte == b'$' && bytes.get(index + 1) == Some(&b'\'') => {
                quote = Some(b"$'");
                index += 1;
            }
            None if byte == b'\'' => quote = Some(b"'"),
            None if byte == b'"' => quote = Some(b"\""),
            None if matches!(byte, b';' | b'&' | b'|') => {
                pieces.push(&line[start..index]);
                while bytes
                    .get(index + 1)
                    .is_some_and(|next| matches!(next, b';' | b'&' | b'|'))
                {
                    index += 1;
                }
                start = index + 1;
            }
            None => {}
        }
        index += 1;
    }
    pieces.push(&line[start.min(line.len())..]);
    pieces
        .into_iter()
        .map(str::trim)
        .filter(|piece| !piece.is_empty())
        .collect()
}
