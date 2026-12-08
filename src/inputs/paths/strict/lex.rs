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
    /// `;`, `;;`, `&`, `&&`, `||`, `|`, `(`, `)`, `!`, or `{` and `}` where they open and close
    /// a group
    Op(&'static str),
    Newline,
    /// A redirection, which doesn't change where the script is
    Redirect(Redirect),
}

/// A redirection's target (`> out` gives `out`; `2>&1` gives nothing), and whether it opens
/// the target to read (`<`, `<>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Redirect {
    pub target: Word,
    /// It reads its target (`<`, `<>`).
    pub reads: bool,
    /// It writes its target: every operator but `<` (`<>` opens it to read and write).
    pub writes: bool,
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
    /// It holds an expansion outside double quotes, which bash splits into words and globs.
    pub split: bool,
    /// Where in `text` each expansion stands, as written (`$D`, `${D}`, `$(…)`); a `$` quoted
    /// or escaped to be literal isn't one.
    pub expansions: Vec<std::ops::Range<usize>>,
    /// It holds an unquoted `*`, `?`, `[` or `]`, which the shell may expand.
    pub globs: bool,
}

/// Characters a literal word may hold unquoted. A `!` is plain text in a script (`!=`): history
/// expansion is off outside an interactive shell, a lone `!` before a blank is negation (an
/// operator), and extglob's `!(…)` needs a `(`, which ends a word.
fn literal_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_-./:=@+,~^%!".contains(c)
}

/// The tokens of `text`, or what the grammar doesn't read and where.
pub(super) fn tokens(text: &str, windows: bool) -> Result<Vec<Token>, (&'static str, usize)> {
    // A carriage return, a vertical tab, a no-break space or other Unicode whitespace splits
    // words where bash doesn't, and `$[` is arithmetic: none is read.
    for (at, c) in text.char_indices() {
        if c == '\r' {
            return Err(("a carriage return", at));
        }
        if c.is_whitespace() && !matches!(c, ' ' | '\t' | '\n') {
            return Err(("whitespace other than spaces, tabs and newlines", at));
        }
    }
    if let Some(at) = text.find("$[") {
        return Err(("an arithmetic `$[ ]`", at));
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut lexer = Lexer {
        text,
        chars,
        index: 0,
        windows,
    };
    let mut out = Vec::new();
    while let Some(token) = lexer.next(out.last().map(|token: &Token| &token.kind))? {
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

    /// The next token; `previous` decides whether a `}` closes a group (only after a separator,
    /// as bash reads it).
    fn next(&mut self, previous: Option<&Kind>) -> Result<Option<Token>, (&'static str, usize)> {
        while matches!(self.peek(0), Some(' ' | '\t')) {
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
            // `!` negates a pipeline only where a command starts; elsewhere it's an argument
            // (`test ! -f x`, `find . ! -name x`), which the word below reads.
            ('!', Some(' ' | '\t')) if starts_a_command(previous) => (op("!"), 1),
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
            // A lone `{}` is a word, as bash leaves it: `find`'s placeholder (#434).
            ('{', Some('}')) if self.lone_braces() => return self.word(at).map(Some),
            // `{` that doesn't open a group starts a word: a brace expansion (`{c,}d`).
            ('{', _) => return Err(("a brace expansion", at)),
            ('}', _) => return Err(("a `{ }` group cigen can't read", at)),
            _ => return self.word(at).map(Some),
        };
        self.index += length;
        Ok(Some(Token { kind, at }))
    }

    /// Whether the next characters are `{}` standing alone as a word, which bash leaves as it
    /// is (no brace expansion). PowerShell reads it as a script block.
    fn lone_braces(&self) -> bool {
        !self.windows
            && self.peek(0) == Some('{')
            && self.peek(1) == Some('}')
            && self
                .peek(2)
                .is_none_or(|next| next.is_whitespace() || ";&|)".contains(next))
    }

    fn word(&mut self, at: usize) -> Result<Token, (&'static str, usize)> {
        let mut text = String::new();
        let mut literal = true;
        let mut expands = false;
        let mut expansions = Vec::new();
        let mut split = false;
        let mut globs = false;
        // The length of the start of the word that's plain, unquoted characters
        let mut plain = None;
        // `~+` is the current directory, `~-` the last one and `~name` a user's home: none of
        // them is a path cigen places. A lone `~` or `~/` stays (the home, or CircleCI's root).
        if self.peek(0) == Some('~')
            && self.peek(1).is_some_and(|next| {
                next != '/' && !next.is_whitespace() && !";&|()<>".contains(next)
            })
        {
            return Err(("a `~` other than `~/`", at));
        }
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
                    globs = true;
                    text.push(c);
                    self.index += 1;
                }
                '\\' if self.windows => {
                    text.push('/');
                    self.index += 1;
                }
                // A lone `\;` is the word `;`: `find`'s `-exec … \;` (#478 review).
                '\\' if text.is_empty()
                    && self.peek(1) == Some(';')
                    && self.peek(2).is_none_or(char::is_whitespace) =>
                {
                    text.push(';');
                    self.index += 2;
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
                            // GitHub puts an expression's value in before the shell runs, quotes
                            // or not.
                            Some('$') if self.rest().starts_with("${{") => {
                                return Err(("an expression in single quotes", here));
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
                            Some('$' | '`') => {
                                let start = text.len();
                                if self.expansion(&mut text)? {
                                    expands = true;
                                    expansions.push(start..text.len());
                                }
                            }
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
                    let start = text.len();
                    if self.expansion(&mut text)? {
                        expands = true;
                        split = true;
                        expansions.push(start..text.len());
                    }
                }
                c if c.is_whitespace() || ";&|()<>".contains(c) => break,
                '{' if text.is_empty() && self.lone_braces() => {
                    text.push_str("{}");
                    self.index += 2;
                }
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
                split,
                expansions,
                globs,
            }),
            at,
        })
    }
}

mod expansion;
mod redirect;

/// Whether a command may start after `previous`: at the start, after a newline or an operator,
/// or after a keyword that a command follows. A keyword anywhere (`echo then ! x`) counts too,
/// which only makes the grammar read the `!` as negation and refuse more.
fn starts_a_command(previous: Option<&Kind>) -> bool {
    match previous {
        None | Some(Kind::Newline | Kind::Op(_)) => true,
        Some(Kind::Word(word)) => matches!(
            word.text.as_str(),
            "if" | "then" | "elif" | "else" | "while" | "until" | "do" | "time"
        ),
        Some(Kind::Redirect(_)) => false,
    }
}
