//! Reading on past a refusal. Trust covers only what cigen can't follow, so what it can read of a
//! refused step, after the refusal as well as before it (a file written by name, a link made),
//! is carried to later steps (#626 review). The step stays refused: reading on only adds to what
//! it leaves, and the moves it reads are thrown away.

use super::lex::Token;
use super::{Carried, Parser, Refusal, Rules};

/// The tokens of `text`, and the refusal of a runner that may be Windows for more than one plain
/// command. When the text can't be split into tokens at all, its lines are read one at a time
/// for what they leave (`read_lines`) before the refusal returns: theirs, when one of them is a
/// refusal `strict_inputs: false` never sets aside (`curl … | sh` after a here-doc).
pub(super) fn tokens(
    text: &str,
    windows: bool,
    rules: &Rules,
    outside: &mut Carried,
) -> Result<(Vec<Token>, Option<Refusal>, super::lex::Reads), Refusal> {
    let (tokens, counted) = super::lex::tokens_counting(text, windows)
        .map_err(|refusal| read_lines(text, text, windows, rules, outside).unwrap_or(refusal))?;
    let single = match windows {
        true => super::windows::single_plain_command(&tokens).err(),
        false => None,
    };
    Ok((tokens, single, counted))
}

impl Parser<'_> {
    /// Reads every command after the refusal that stopped [`Parser::list`], one list item at a
    /// time from the next separator, for what it writes and links. What it refuses is skipped.
    /// `refused` says a command was refused where the parser stands, so reading resumes after
    /// it; otherwise it starts from the first token. Returns the first refusal there that
    /// `strict_inputs: false` never sets aside (`sh gen.sh` after `dd of=gen.sh`, `curl -o
    /// ~/.npmrc …`), if any.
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
                if unseen.is_none() && super::why::never_aside(refusal.0) {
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
/// other line is cut at its command separators, outside quotes and substitutions, and each piece
/// that can is read. A piece that can't is read for the commands of its substitutions
/// (`cat <<< "$(curl -o a.sh …)"`). A here-doc's body may read as commands too, which can only
/// add to what is carried. Returns the first refusal of a line or piece that `strict_inputs:
/// false` never sets aside, placed in `whole`, the step's text.
pub(super) fn read_lines(
    whole: &str,
    text: &str,
    windows: bool,
    rules: &Rules,
    outside: &mut Carried,
) -> Option<Refusal> {
    let mut unseen = None;
    // A refusal of `part`, placed in `whole`: every part is a slice of it.
    let note = |part: &str, result: Result<_, Refusal>, unseen: &mut Option<Refusal>| {
        if let Err((why, at)) = result
            && unseen.is_none()
            && super::why::never_aside(why)
        {
            let offset = part.as_ptr() as usize - whole.as_ptr() as usize;
            *unseen = Some((why, at.saturating_add(offset)));
        }
    };
    for line in text.lines() {
        if super::lex::tokens(line, windows).is_ok() {
            note(
                line,
                super::read(line, windows, rules, outside),
                &mut unseen,
            );
            continue;
        }
        let (pieces, _) = scan(line);
        for piece in pieces {
            if super::lex::tokens(piece, windows).is_ok() {
                note(
                    piece,
                    super::read(piece, windows, rules, outside),
                    &mut unseen,
                );
                continue;
            }
            for body in scan(piece).1 {
                let found = read_lines(whole, body, windows, rules, outside);
                unseen = unseen.or(found);
            }
        }
    }
    unseen
}

/// Where a scan of a line stands: in a quote, or in a substitution or parenthesis opened at
/// `start` (`$(` or a backquote; a bare `(` holds no body).
#[derive(Clone, Copy)]
enum Within {
    Single,
    Double,
    Ansi,
    Paren { body: Option<usize> },
    Tick { start: usize },
}

/// `line` cut at `;`, `&&`, `||`, `|`, `|&` and `&` outside quotes (`'…'`, `"…"`, `$'…'`) and
/// substitutions (`$( )`, backquotes), with the bodies of its outermost substitutions.
fn scan(line: &str) -> (Vec<&str>, Vec<&str>) {
    let bytes = line.as_bytes();
    let (mut pieces, mut bodies) = (Vec::new(), Vec::new());
    let (mut start, mut index) = (0, 0);
    let mut stack: Vec<Within> = Vec::new();
    // Whether a substitution encloses the one that just closed.
    let enclosed = |stack: &[Within]| {
        (stack.iter()).any(|within| {
            matches!(
                within,
                Within::Tick { .. } | Within::Paren { body: Some(_) }
            )
        })
    };
    while index < bytes.len() {
        let byte = bytes[index];
        let next = bytes.get(index + 1).copied();
        match stack.last().copied() {
            Some(Within::Single) => {
                if byte == b'\'' {
                    stack.pop();
                }
            }
            Some(Within::Ansi) => match byte {
                b'\\' => index += 1,
                b'\'' => {
                    stack.pop();
                }
                _ => {}
            },
            Some(Within::Tick { start }) => match byte {
                b'\\' => index += 1,
                b'`' => {
                    let body = &line[start..index];
                    stack.pop();
                    if !enclosed(&stack) {
                        bodies.push(body);
                    }
                }
                _ => {}
            },
            Some(Within::Double) => match byte {
                b'\\' => index += 1,
                b'"' => {
                    stack.pop();
                }
                b'$' if next == Some(b'(') => {
                    stack.push(Within::Paren {
                        body: Some(index + 2),
                    });
                    index += 1;
                }
                b'`' => stack.push(Within::Tick { start: index + 1 }),
                _ => {}
            },
            within => {
                let top = within.is_none();
                match byte {
                    b'\\' => index += 1,
                    b'$' if next == Some(b'\'') => {
                        stack.push(Within::Ansi);
                        index += 1;
                    }
                    b'$' if next == Some(b'(') => {
                        stack.push(Within::Paren {
                            body: Some(index + 2),
                        });
                        index += 1;
                    }
                    b'\'' => stack.push(Within::Single),
                    b'"' => stack.push(Within::Double),
                    b'`' => stack.push(Within::Tick { start: index + 1 }),
                    b'(' if !top => stack.push(Within::Paren { body: None }),
                    b')' if !top => {
                        if let Some(Within::Paren { body: Some(open) }) = stack.pop()
                            && !enclosed(&stack)
                        {
                            bodies.push(&line[open..index]);
                        }
                    }
                    b';' | b'&' | b'|' if top => {
                        pieces.push(&line[start..index]);
                        while bytes
                            .get(index + 1)
                            .is_some_and(|next| matches!(next, b';' | b'&' | b'|'))
                        {
                            index += 1;
                        }
                        start = index + 1;
                    }
                    _ => {}
                }
            }
        }
        index += 1;
    }
    pieces.push(&line[start.min(line.len())..]);
    let pieces = (pieces.into_iter().map(str::trim))
        .filter(|piece| !piece.is_empty())
        .collect();
    (pieces, bodies)
}
