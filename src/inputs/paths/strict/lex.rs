//! The strict grammar's words and operators. Anything outside the small set it reads is an
//! error naming what it met, so a script is read exactly or not at all.

use crate::inputs::paths::strict::why::Why;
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
    /// It replaces the command's standard input: any `<` operator without a descriptor
    /// (`<`, `<&3`, `<>`), or one on descriptor 0 (`0<`, `0>&3`).
    pub stdin: bool,
    /// It replaces the command's standard output: any `>` or `&>` operator without a
    /// descriptor (`>`, `>>`, `>&2`, `&>`), or one on descriptor 1 (`1>`). `2>/dev/null` and
    /// `2>&1` leave it going down a pipe.
    pub stdout: bool,
    /// It empties its target before writing (`>`, `>|`, `&>`, `>& file`), unlike `>>`.
    pub truncates: bool,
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
    /// It holds a `*`, `?` or `[` outside quotes, which bash matches against file names.
    pub glob: bool,
    /// A brace expansion made it (`tools/{a,b}.sh`). Only the grammar expands braces: the
    /// tokens the paths come from (`shell_tokens`) keep them, so it's a value cigen can't see
    /// wherever it may name a script.
    pub braced: bool,
    /// Where in `text` each expansion stands, as written (`$D`, `${D}`, `$(…)`); a `$` quoted
    /// or escaped to be literal isn't one.
    pub expansions: Vec<std::ops::Range<usize>>,
    /// For each of `expansions`, whether it stands inside double quotes, where bash neither
    /// splits nor globs what it gives.
    pub quoted: Vec<bool>,
    /// Quotes are all that keep it from being `literal`: nothing in it expands or globs
    /// (`"./tools/x.sh"`). A quoted path may name a program (#665); a quoted keyword or builtin
    /// isn't one.
    pub only_quoted: bool,
    /// It's one single-quoted string and nothing else (`'.[0].name'`), under bash or sh: no
    /// character in it expands, splits or globs.
    pub single_quoted: bool,
}

/// Characters a literal word may hold unquoted. A `!` is plain text in a script (`!=`): history
/// expansion is off outside an interactive shell, a lone `!` before a blank is negation (an
/// operator), and extglob's `!(…)` needs a `(`, which ends a word.
fn literal_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_-./:=@+,~^%!".contains(c)
}

/// The tokens of `text`, or what the grammar doesn't read and where.
pub(super) fn tokens(text: &str, windows: bool) -> Result<Vec<Token>, (Why, usize)> {
    lexed(text, windows, None).map(|(tokens, _)| tokens)
}

/// [`tokens`], with arithmetic on variables read as a number (`$((attempt * 15))`), and each
/// variable it reads with where: the parser lets each stand only inside a loop that counts
/// over literal numbers with that name (`counters`).
pub(super) fn tokens_counting(text: &str, windows: bool) -> Result<Counted, (Why, usize)> {
    lexed(text, windows, Some(Vec::new()))
        .map(|(tokens, counted)| (tokens, counted.unwrap_or_default()))
}

/// Tokens, with the variables arithmetic in them reads and where.
pub(super) type Counted = (Vec<Token>, Reads);

/// The variables arithmetic reads, each with where (`tokens_counting`).
pub(super) type Reads = Vec<(String, usize)>;

fn lexed(
    text: &str,
    windows: bool,
    counted: Option<Reads>,
) -> Result<(Vec<Token>, Option<Reads>), (Why, usize)> {
    // A carriage return, a vertical tab, a no-break space or other Unicode whitespace splits
    // words where bash doesn't, and `$[` is arithmetic: none is read.
    for (at, c) in text.char_indices() {
        if c == '\r' {
            return Err((Why::CarriageReturn, at));
        }
        if c.is_whitespace() && !matches!(c, ' ' | '\t' | '\n') {
            return Err((Why::Whitespace, at));
        }
    }
    if let Some(at) = text.find("$[") {
        return Err((Why::ArithmeticBracket, at));
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut lexer = Lexer {
        text,
        chars,
        index: 0,
        windows,
        pending: Vec::new(),
        counted,
    };
    let mut out = Vec::new();
    while let Some(token) = lexer.next(out.last().map(|token: &Token| &token.kind))? {
        out.push(token);
    }
    Ok((out, lexer.counted))
}

struct Lexer<'a> {
    text: &'a str,
    chars: Vec<(usize, char)>,
    index: usize,
    windows: bool,
    /// The words a brace expansion made after the first, given out before reading on.
    pending: Vec<Token>,
    /// When reading arithmetic on variables (`tokens_counting`): each variable read, and where.
    counted: Option<Reads>,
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
    fn next(&mut self, previous: Option<&Kind>) -> Result<Option<Token>, (Why, usize)> {
        if !self.pending.is_empty() {
            return Ok(Some(self.pending.remove(0)));
        }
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
                return Err((Why::CaseFallsThrough, at));
            }
            (';', Some(';')) => (op(";;"), 2),
            (';', Some('&')) => return Err((Why::CaseFallsThrough, at)),
            (';', _) => (op(";"), 1),
            ('&', Some('&')) => (op("&&"), 2),
            ('&', Some('>')) => return self.redirect(at, None),
            ('&', _) => (op("&"), 1),
            ('|', Some('|')) => (op("||"), 2),
            ('|', Some('&')) => return Err((Why::PipeBoth, at)),
            ('|', _) => (op("|"), 1),
            ('(', Some('(')) => return Err((Why::ArithmeticCommand, at)),
            ('(', _) => (op("("), 1),
            (')', _) => (op(")"), 1),
            // `!` negates a pipeline only where a command starts; elsewhere it's an argument
            // (`test ! -f x`, `find . ! -name x`), which the word below reads.
            ('!', Some(' ' | '\t')) if starts_a_command(previous) => (op("!"), 1),
            ('<' | '>', _) => return self.redirect(at, None),
            (digit, Some('<' | '>')) if digit.is_ascii_digit() => {
                self.index += 1;
                return self.redirect(at, Some(digit));
            }
            ('{', next) if next.is_none_or(char::is_whitespace) => (op("{"), 1),
            ('}', next)
                if next.is_none_or(|c| c.is_whitespace() || ";)|&".contains(c))
                    && matches!(previous, Some(Kind::Op(";" | "&")) | Some(Kind::Newline)) =>
            {
                (op("}"), 1)
            }
            // `{` that doesn't open a group starts a word: a brace expansion (`{c,}d`).
            ('{', _) if self.windows => return Err((Why::Brace, at)),
            ('{', _) => return self.word(at).map(Some),
            ('}', _) => return Err((Why::Group, at)),
            _ => return self.word(at).map(Some),
        };
        self.index += length;
        Ok(Some(Token { kind, at }))
    }
}

mod brace;
mod expansion;
pub(super) use expansion::token_expression;
pub(in crate::inputs::paths::strict) use expansion::trimmed_class;
pub(super) mod number;
pub(in crate::inputs) use number::numbers_replaced;
mod redirect;
mod word;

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
