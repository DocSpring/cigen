//! The strict grammar's words and operators. Anything outside the small set it reads is an
//! error naming what it met, so a script is read exactly or not at all.

/// A word or operator, with where it starts in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Token {
    pub kind: Kind,
    pub at: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Kind {
    Word(Word),
    /// `;`, `&&`, `||`, `|`, `(`, `)` or `!`
    Op(&'static str),
    Newline,
    /// A redirection with its target (`> out`, `2>&1`), which doesn't change where the script is
    Redirect,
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

/// The tokens of `text`, or what the grammar doesn't read and where.
pub(super) fn tokens(text: &str, windows: bool) -> Result<Vec<Token>, (&'static str, usize)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut lexer = Lexer {
        text,
        chars,
        index: 0,
        windows,
    };
    let mut out = Vec::new();
    while let Some(token) = lexer.next()? {
        out.push(token);
    }
    Ok(out)
}

struct Lexer<'a> {
    text: &'a str,
    chars: Vec<(usize, char)>,
    index: usize,
    windows: bool,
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

    fn next(&mut self) -> Result<Option<Token>, (&'static str, usize)> {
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
                return self.next();
            }
            ('\n', _) => (Kind::Newline, 1),
            (';', Some(';')) => return Err(("a `case` branch", at)),
            (';', _) => (op(";"), 1),
            ('&', Some('&')) => (op("&&"), 2),
            ('&', Some('>')) => return self.redirect(at),
            ('&', _) => return Err(("a list sent to the background", at)),
            ('|', Some('|')) => (op("||"), 2),
            ('|', Some('&')) => return Err(("`|&`", at)),
            ('|', _) => (op("|"), 1),
            ('(', _) => (op("("), 1),
            (')', _) => (op(")"), 1),
            ('!', Some(' ' | '\t')) => (op("!"), 1),
            ('<' | '>', _) => return self.redirect(at),
            (digit, Some('<' | '>')) if digit.is_ascii_digit() => {
                self.index += 1;
                return self.redirect(at);
            }
            ('{' | '}', next) if next.is_none_or(char::is_whitespace) || c == '}' => {
                return Err(("a `{ }` group", at));
            }
            _ => return self.word(at).map(Some),
        };
        self.index += length;
        Ok(Some(Token { kind, at }))
    }

    /// A redirection: its operator, then its target word unless the operator names a
    /// descriptor (`>&2`). Here-docs, here-strings and process substitutions are refused.
    fn redirect(&mut self, at: usize) -> Result<Option<Token>, (&'static str, usize)> {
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
        if operator.ends_with('&') && descriptor {
            self.index += 1;
        } else {
            while matches!(self.peek(0), Some(' ' | '\t')) {
                self.index += 1;
            }
            match self.peek(0) {
                Some(c) if !c.is_whitespace() && !";&|()<>".contains(c) => {
                    self.word(self.at())?;
                }
                _ => return Err(("a redirection with no target", at)),
            }
        }
        Ok(Some(Token {
            kind: Kind::Redirect,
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
                            Some('$' | '\\' | '`') => {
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
                literal: literal || text == "[",
                text,
                expands,
                assignment,
            }),
            at,
        })
    }
}

mod expansion;
