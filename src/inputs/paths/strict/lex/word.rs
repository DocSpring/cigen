//! A strict word: literal characters, quotes, expansions, globs and one brace group of literal
//! alternatives ([`super::brace`]).

use super::brace::Alternative;
use super::{Kind, Lexer, Token, Word, literal_char};
use crate::inputs::paths::strict::why::Why;

impl Lexer<'_> {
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

    /// The length of a group at the lexer's `{` that bash leaves as written: plain characters
    /// to the `}`, with no comma or `..` to expand (`-I{}`, `{name}`). `*` and `?` stay out,
    /// as globs.
    fn plain_group(&self) -> Option<usize> {
        if self.windows || self.peek(0) != Some('{') {
            return None;
        }
        let mut length = 1;
        loop {
            match self.peek(length)? {
                '}' => return Some(length + 1),
                '.' if self.peek(length + 1) == Some('.') => return None,
                ',' => return None,
                c if super::literal_char(c) => length += 1,
                _ => return None,
            }
        }
    }

    pub(super) fn word(&mut self, at: usize) -> Result<Token, (Why, usize)> {
        let word_start = self.index;
        let mut text = String::new();
        let mut literal = true;
        // Something but quotes keeps it from being literal: an expansion, a glob, braces.
        let mut not_only_quotes = false;
        let mut expands = false;
        let mut expansions = Vec::new();
        let mut quoted = Vec::new();
        let mut split = false;
        let mut glob = false;
        // Where the brace group's alternatives go in `text`, and the alternatives
        let mut braces: Option<(usize, Vec<Alternative>)> = None;
        // The length of the start of the word that's plain, unquoted characters
        let mut plain = None;
        // `~+` is the current directory, `~-` the last one and `~name` a user's home: none of
        // them is a path cigen places. A lone `~` or `~/` stays (the home, or CircleCI's root).
        if self.peek(0) == Some('~')
            && self.peek(1).is_some_and(|next| {
                next != '/' && !next.is_whitespace() && !";&|()<>".contains(next)
            })
        {
            return Err((Why::Tilde, at));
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
                    not_only_quotes = true;
                    glob |= c != ']';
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
                '\\' => return Err((Why::BackslashEscape, here)),
                '\'' => {
                    literal = false;
                    self.index += 1;
                    loop {
                        match self.peek(0) {
                            None => return Err((Why::QuoteNeverCloses, here)),
                            Some('\'') => break,
                            // Literal under bash and sh; still refused under PowerShell and cmd.
                            Some('$' | '\\' | '`') if self.windows => {
                                return Err((Why::WindowsSingleQuote, here));
                            }
                            // GitHub puts an expression's value in before the shell runs, quotes
                            // or not.
                            Some('$') if self.rest().starts_with("${{") => {
                                return Err((Why::ExpressionInSingleQuotes, here));
                            }
                            Some(c) => {
                                // A backslash in quotes: how many bash removes depends on the
                                // quotes and what follows, so the word isn't taken as a path
                                // (#946's review).
                                not_only_quotes |= c == '\\';
                                text.push(c);
                            }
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
                            None => return Err((Why::QuoteNeverCloses, here)),
                            Some('"') => break,
                            // The escapes POSIX gives a meaning in double quotes stand for the
                            // character after them. Before any other character but a newline (a
                            // line continuation, which joins lines) the backslash is itself, as in
                            // bash (`"a\tb"` is `a`, `\`, `t`, `b`).
                            Some('\\') if !self.windows => {
                                // How many backslashes bash removes here depends on what
                                // follows: the word isn't taken as a path (#946's review).
                                not_only_quotes = true;
                                match self.peek(1) {
                                    Some(c @ ('"' | '\\' | '$' | '`')) => {
                                        text.push(c);
                                        self.index += 2;
                                    }
                                    Some('\n') | None => {
                                        return Err((Why::BackslashInDoubleQuotes, here));
                                    }
                                    Some(_) => {
                                        text.push('\\');
                                        self.index += 1;
                                    }
                                }
                            }
                            Some('\\') => return Err((Why::BackslashInDoubleQuotes, here)),
                            Some('$' | '`') => {
                                not_only_quotes = true;
                                let start = text.len();
                                if self.expansion(&mut text)? {
                                    expands = true;
                                    expansions.push(start..text.len());
                                    quoted.push(true);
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
                    not_only_quotes = true;
                    let start = text.len();
                    if self.expansion(&mut text)? {
                        expands = true;
                        split = true;
                        expansions.push(start..text.len());
                        quoted.push(false);
                    }
                }
                c if c.is_whitespace() || ";&|()<>".contains(c) => break,
                // A lone `{}` is a word, as bash leaves it: `find`'s placeholder (#434).
                '{' if text.is_empty() && self.lone_braces() => {
                    text.push_str("{}");
                    self.index += 2;
                }
                // A group bash doesn't expand is the text it holds, braces and all.
                '{' if let Some(length) = self.plain_group() => {
                    for offset in 0..length {
                        text.extend(self.peek(offset));
                    }
                    self.index += length;
                }
                '{' if braces.is_none() && !self.windows => {
                    literal = false;
                    not_only_quotes = true;
                    braces = Some((text.len(), self.brace()?));
                }
                '{' | '}' => return Err((Why::Brace, here)),
                _ => return Err((Why::Character, here)),
            }
        }
        let plain = plain.unwrap_or(text.len());
        let written = &self.text[self
            .chars
            .get(word_start)
            .map_or(self.text.len(), |(at, _)| *at)..self.at()];
        let single_quoted = !self.windows
            && self.index - word_start >= 2
            && written.starts_with('\'')
            && written.ends_with('\'')
            && written.matches('\'').count() == 2;
        let assignment = text[..plain].split_once('=').is_some_and(|(name, _)| {
            !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !name.starts_with(|c: char| c.is_ascii_digit())
        });
        let Some((place, alternatives)) = braces else {
            return Ok(Token {
                kind: Kind::Word(Word {
                    literal: literal || text == "[" || text == "[[",
                    text,
                    expands,
                    assignment,
                    split,
                    glob,
                    braced: false,
                    expansions,
                    quoted,
                    only_quoted: !literal && !not_only_quotes,
                    single_quoted,
                }),
                at,
            });
        };
        // Bash expands braces before parameters, and not in an assignment: neither is read.
        if expands || assignment {
            return Err((Why::BraceBesideExpansion, at));
        }
        let (before, after) = text.split_at(place);
        let mut words = alternatives.into_iter().map(|alternative| Token {
            kind: Kind::Word(Word {
                text: format!("{before}{}{after}", alternative.text),
                literal: false,
                expands: false,
                assignment: false,
                split: false,
                glob: glob || alternative.glob,
                braced: true,
                expansions: Vec::new(),
                quoted: Vec::new(),
                only_quoted: false,
                single_quoted: false,
            }),
            at,
        });
        let first = words.next().expect("a brace group has two alternatives");
        self.pending.extend(words);
        Ok(first)
    }
}
