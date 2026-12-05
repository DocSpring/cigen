//! The strict grammar's words and operators. Anything outside the small set it reads is an
//! error naming what it met, so a script is read exactly or not at all.

use std::collections::BTreeSet;

/// A word or operator, with where it starts in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Token {
    pub kind: Kind,
    pub at: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Kind {
    Word(Word),
    /// `;`, `;;`, `&`, `&&`, `||`, `|`, `(`, `)`, `!`, or `{` and `}` where they open and close
    /// a group
    Op(&'static str),
    Newline,
    /// A redirection, with its target's text (`> out` gives `out`; `2>&1` gives nothing), which
    /// doesn't change where the script is
    Redirect(String),
    /// A here-doc, its body already read as data (`heredoc.rs`)
    HereDoc,
}

/// A word, quotes removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Word {
    pub text: String,
    /// Nothing in it expands, globs or was quoted, so it can name a command (`[` too).
    pub literal: bool,
    /// It holds a `$` expansion.
    pub expands: bool,
    /// It's `NAME=…` with the name and `=` unquoted, so it assigns rather than names a command.
    pub assignment: bool,
}

/// Characters a literal word may hold unquoted.
fn literal_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_-./:=@+,~^%".contains(c)
}

/// The tokens of `text`, or what the grammar doesn't read and where. `plain_matrix` names the
/// matrix keys whose every value is a plain word (`${{ matrix.<key> }}` may stand in an
/// argument).
pub(super) fn tokens(
    text: &str,
    windows: bool,
    plain_matrix: &BTreeSet<String>,
) -> Result<Vec<Token>, (&'static str, usize)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut lexer = Lexer {
        text,
        chars,
        index: 0,
        windows,
        plain_matrix,
        pending: Vec::new(),
    };
    let mut out = Vec::new();
    while let Some(token) = lexer.next(out.last().map(|token: &Token| &token.kind))? {
        out.push(token);
    }
    if let Some(doc) = lexer.pending.first() {
        return Err(("a here-doc that never ends", doc.at));
    }
    Ok(out)
}

struct Lexer<'a> {
    text: &'a str,
    chars: Vec<(usize, char)>,
    index: usize,
    windows: bool,
    plain_matrix: &'a BTreeSet<String>,
    /// Here-docs whose bodies start after the next newline
    pending: Vec<heredoc::Pending>,
}

impl Lexer<'_> {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.index + ahead).map(|(_, c)| *c)
    }

    fn at(&self) -> usize {
        self.chars
            .get(self.index)
            .map_or(self.text.len(), |(at, _)| *at)
    }

    fn rest(&self) -> &str {
        &self.text[self.at()..]
    }

    /// The next token; `previous` decides whether a `}` closes a group (only after a separator,
    /// as bash reads it).
    fn next(&mut self, previous: Option<&Kind>) -> Result<Option<Token>, (&'static str, usize)> {
        while matches!(self.peek(0), Some(' ' | '\t' | '\r')) {
            self.index += 1;
        }
        let at = self.at();
        let Some(c) = self.peek(0) else {
            return Ok(None);
        };
        let two = (c, self.peek(1));
        let op = |kind: &'static str| Kind::Op(kind);
        let (kind, length) = match two {
            ('#', _) => {
                while self.peek(0).is_some_and(|c| c != '\n') {
                    self.index += 1;
                }
                return self.next(previous);
            }
            ('\n', _) => {
                self.index += 1;
                self.bodies()?;
                return Ok(Some(Token {
                    kind: Kind::Newline,
                    at,
                }));
            }
            (';', Some(';')) if self.peek(2) == Some('&') => {
                return Err(("a `case` branch that falls through", at));
            }
            (';', Some(';')) => (op(";;"), 2),
            (';', Some('&')) => return Err(("a `case` branch that falls through", at)),
            (';', _) => (op(";"), 1),
            ('&', Some('&')) => (op("&&"), 2),
            ('&', Some('>')) => return self.redirect(at),
            ('&', _) => (op("&"), 1),
            ('|', Some('|')) => (op("||"), 2),
            ('|', Some('&')) => return Err(("`|&`", at)),
            ('|', _) => (op("|"), 1),
            ('(', Some('(')) => return Err(("an arithmetic command", at)),
            ('(', _) => (op("("), 1),
            (')', _) => (op(")"), 1),
            ('!', Some(' ' | '\t')) => (op("!"), 1),
            ('<' | '>', _) => return self.redirect(at),
            (digit, Some('<' | '>')) if digit.is_ascii_digit() => {
                self.index += 1;
                return self.redirect(at);
            }
            ('{', next) if next.is_none_or(char::is_whitespace) => (op("{"), 1),
            ('}', next)
                if next.is_none_or(|c| c.is_whitespace() || ";)|&".contains(c))
                    && matches!(previous, Some(Kind::Op(";" | "&")) | Some(Kind::Newline)) =>
            {
                (op("}"), 1)
            }
            // `{` that doesn't open a group starts a word: a brace expansion (`{c,}d`).
            ('{', _) => return Err(("a brace expansion", at)),
            ('}', _) => return Err(("a `{ }` group cigen can't read", at)),
            _ => return self.word(at).map(Some),
        };
        self.index += length;
        Ok(Some(Token { kind, at }))
    }

    /// A redirection: its operator, then its target word unless the operator names a
    /// descriptor (`>&2`). Here-strings and process substitutions are refused; a here-doc is
    /// read by `heredoc.rs`.
    fn redirect(&mut self, at: usize) -> Result<Option<Token>, (&'static str, usize)> {
        let rest = self.rest();
        if rest.starts_with("<<<") {
            return Err(("a here-string", at));
        }
        if rest.starts_with("<<") {
            return self.here_doc(at).map(Some);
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
        let mut target = String::new();
        if operator.ends_with('&') && descriptor {
            self.index += 1;
        } else {
            while matches!(self.peek(0), Some(' ' | '\t')) {
                self.index += 1;
            }
            match self.peek(0) {
                Some(c) if !c.is_whitespace() && !";&|()<>".contains(c) => {
                    if let Kind::Word(word) = self.word(self.at())?.kind {
                        target = word.text;
                    }
                }
                _ => return Err(("a redirection with no target", at)),
            }
        }
        Ok(Some(Token {
            kind: Kind::Redirect(target),
            at,
        }))
    }

    fn word(&mut self, at: usize) -> Result<Token, (&'static str, usize)> {
        let mut text = String::new();
        let mut literal = true;
        let mut expands = false;
        // The length of the start of the word that's plain, unquoted characters
        let mut plain = None;
        while let Some(c) = self.peek(0) {
            let here = self.at();
            if !literal_char(c) {
                plain.get_or_insert(text.len());
            }
            match c {
                c if literal_char(c) => {
                    text.push(c);
                    self.index += 1;
                }
                '*' | '?' | '[' | ']' => {
                    literal = false;
                    text.push(c);
                    self.index += 1;
                }
                '\\' if self.windows => {
                    text.push('/');
                    self.index += 1;
                }
                '\\' => return Err(("a backslash escape", here)),
                '\'' => {
                    literal = false;
                    self.index += 1;
                    loop {
                        match self.peek(0) {
                            None => return Err(("a quote that never closes", here)),
                            Some('\'') => break,
                            // Literal under bash and sh; still refused under PowerShell and cmd.
                            Some('$' | '\\' | '`') if self.windows => {
                                return Err(("a `$`, `\\` or backtick in single quotes", here));
                            }
                            Some(c) => text.push(c),
                        }
                        self.index += 1;
                    }
                    self.index += 1;
                }
                '"' => {
                    literal = false;
                    self.index += 1;
                    loop {
                        match self.peek(0) {
                            None => return Err(("a quote that never closes", here)),
                            Some('"') => break,
                            // Only the escapes POSIX gives a meaning in double quotes, which
                            // stand for the character after them.
                            Some('\\') if !self.windows => match self.peek(1) {
                                Some(c @ ('"' | '\\' | '$' | '`')) => {
                                    text.push(c);
                                    self.index += 2;
                                }
                                _ => return Err(("a backslash in double quotes", here)),
                            },
                            Some('\\') => return Err(("a backslash in double quotes", here)),
                            Some('$' | '`') => expands |= self.expansion(&mut text)?,
                            Some(c) => {
                                text.push(c);
                                self.index += 1;
                            }
                        }
                    }
                    self.index += 1;
                }
                '$' | '`' => {
                    literal = false;
                    expands |= self.expansion(&mut text)?;
                }
                c if c.is_whitespace() || ";&|()<>".contains(c) => break,
                '{' | '}' => return Err(("a brace expansion", here)),
                _ => return Err(("a character cigen doesn't read in a word", here)),
            }
        }
        let plain = plain.unwrap_or(text.len());
        let assignment = text[..plain].split_once('=').is_some_and(|(name, _)| {
            !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !name.starts_with(|c: char| c.is_ascii_digit())
        });
        Ok(Token {
            kind: Kind::Word(Word {
                literal: literal || text == "[" || text == "[[",
                text,
                expands,
                assignment,
            }),
            at,
        })
    }
}

mod expansion;
mod heredoc;
