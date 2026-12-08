//! `go.mod` and `go.work` split into lines of tokens, as the go command's own lexer splits them
//! (`golang.org/x/mod/modfile`, `read.go`): `(`, `)`, `[`, `]`, `{`, `}` and `,` are tokens of
//! their own wherever they are (`replace(` is the directive `replace` and a `(`), a `//`
//! comment runs to the end of its line, a quoted (`"`) or backquoted string is one token, and
//! anything else between spaces is a word. Splitting on spaces alone once read `replace(` as an
//! unknown directive, so its targets weren't inputs.

/// One token of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Token {
    /// A word, or a string with its quotes taken off.
    Text(String),
    /// One of `(`, `)`, `[`, `]`, `{`, `}`, `,`.
    Punct(char),
}

impl Token {
    pub(super) fn is(&self, punct: char) -> bool {
        *self == Token::Punct(punct)
    }

    pub(super) fn text(&self) -> Option<&str> {
        match self {
            Token::Text(text) => Some(text),
            Token::Punct(_) => None,
        }
    }
}

const PUNCT: &[char] = &['(', ')', '[', ']', '{', '}', ','];

/// The lines of `text` that hold tokens, each a list of them; comments and blank lines are left
/// out.
pub(super) fn lines(text: &str) -> Vec<Vec<Token>> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let tokens = tokens(line);
        if !tokens.is_empty() {
            lines.push(tokens);
        }
    }
    lines
}

fn tokens(line: &str) -> Vec<Token> {
    let chars: Vec<char> = line.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        if c.is_whitespace() {
            at += 1;
        } else if c == '/' && chars.get(at + 1) == Some(&'/') {
            break;
        } else if PUNCT.contains(&c) {
            tokens.push(Token::Punct(c));
            at += 1;
        } else if c == '"' || c == '`' {
            let (text, end) = string(&chars, at);
            tokens.push(Token::Text(text));
            at = end;
        } else {
            let start = at;
            while at < chars.len()
                && !chars[at].is_whitespace()
                && !PUNCT.contains(&chars[at])
                && !(chars[at] == '/' && chars.get(at + 1) == Some(&'/'))
            {
                at += 1;
            }
            tokens.push(Token::Text(chars[start..at].iter().collect()));
        }
    }
    tokens
}

/// The string that starts at `start` with its quotes taken off and `"`'s escapes read, and
/// where it ends. An unterminated string, which the go command refuses, runs to the line's end.
fn string(chars: &[char], start: usize) -> (String, usize) {
    let quote = chars[start];
    let mut text = String::new();
    let mut at = start + 1;
    while at < chars.len() {
        let c = chars[at];
        at += 1;
        if c == quote {
            return (text, at);
        }
        if c == '\\' && quote == '"' && at < chars.len() {
            let escaped = chars[at];
            at += 1;
            text.push(match escaped {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                other => other,
            });
        } else {
            text.push(c);
        }
    }
    (text, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        tokens(line)
            .into_iter()
            .map(|token| match token {
                Token::Text(text) => text,
                Token::Punct(c) => c.to_string(),
            })
            .collect()
    }

    #[test]
    fn punctuation_is_a_token_wherever_it_is() {
        assert_eq!(words("replace("), ["replace", "("]);
        assert_eq!(words("use(./a)"), ["use", "(", "./a", ")"]);
        assert_eq!(words("\tx => ./lib // why"), ["x", "=>", "./lib"]);
        assert_eq!(words("go 1.23//c"), ["go", "1.23"]);
    }

    #[test]
    fn strings_are_one_token_and_keep_slashes() {
        assert_eq!(words("use \"./a b//c\" // c"), ["use", "./a b//c"]);
        assert_eq!(words("use `./x(y)`"), ["use", "./x(y)"]);
        assert_eq!(words(r#"use "./a\"b""#), ["use", "./a\"b"]);
    }
}
