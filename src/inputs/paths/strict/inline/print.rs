//! One-line programs that only print: `python -c 'print("a", x)'`, `ruby -e 'print RUBY_VERSION'`,
//! `node -p '"v" + 1'`, `node -e 'console.log("a")'`. The whole program is one print whose
//! arguments are literals and names joined by `+`: no call, subscript, attribute, import,
//! interpolated string (an f-string, `#{}`, a template literal) or backtick. Ruby names must be
//! constants, since a bare lowercase name there calls a method (`puts exit`). Anything else is a
//! program that may run one.

use super::{Inline, cluster};

/// A piece of a one-line program.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// A string or a number.
    Literal,
    Name(String),
    Punct(char),
}

/// Which language's strings and names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Language {
    Python,
    Ruby,
    Node,
}

/// What `python` with `texts` does: `-c` and options that take no file or module.
pub(super) fn python(texts: &[&str]) -> Inline {
    let code = code(texts, 'c', "bBdEhiIOqsSuvx", "WX");
    verdict(
        code.and_then(|code| tokens(code, Language::Python))
            .is_some_and(|tokens| {
                let rest = call(&tokens, "print", Language::Python);
                rest.is_some_and(end)
            }),
    )
}

/// What `ruby` with `texts` does: one `-e` and options that load nothing.
pub(super) fn ruby(texts: &[&str]) -> Inline {
    // `--disable=gems` and its kin turn loading off, so they load nothing (#431).
    let texts: Vec<&str> = (texts.iter().copied())
        .filter(|text| !text.starts_with("--disable=") && !text.starts_with("--disable-"))
        .collect();
    let texts = texts.as_slice();
    // ruby reads options after the code too (`ruby -e 'puts 1' -r./tools/x`).
    let after = texts.iter().enumerate().find_map(|(at, text)| {
        let letters = cluster(text)?;
        // The code is the rest of the cluster after `e`, or the next word.
        let joined = !letters.split_once('e')?.1.is_empty();
        Some(if joined { at + 1 } else { at + 2 })
    });
    if after.is_some_and(|at| texts.iter().skip(at).any(|text| text.starts_with('-'))) {
        return Inline::Runs;
    }
    let code = code(texts, 'e', "wv", "W");
    verdict(
        code.and_then(|code| tokens(code, Language::Ruby))
            .is_some_and(|tokens| {
                let Some(Token::Name(name)) = tokens.first() else {
                    return false;
                };
                if !matches!(name.as_str(), "print" | "puts" | "p") {
                    return false;
                }
                if tokens.get(1) == Some(&Token::Punct('(')) {
                    return call(&tokens, name, Language::Ruby).is_some_and(end);
                }
                arguments(&tokens[1..], Language::Ruby).is_some_and(end)
            }),
    )
}

/// What `node` with `texts` does: `-p` with an expression, or `-e` with one `console.log`.
pub(super) fn node(texts: &[&str]) -> Inline {
    // node reads options after the code too (`node -p 1 -r ./tools` loads `tools/index.js`).
    let (print, code) = match texts {
        [_, _, rest @ ..] if rest.iter().any(|text| text.starts_with('-')) => {
            return Inline::Runs;
        }
        [option, code, ..] if matches!(*option, "-p" | "-pe" | "--print") => (true, *code),
        [option, code, ..] if matches!(*option, "-e" | "--eval") => (false, *code),
        _ => return Inline::Runs,
    };
    verdict(tokens(code, Language::Node).is_some_and(|tokens| {
        if print {
            return expression(&tokens, Language::Node).is_some_and(end);
        }
        let console = [Token::Name("console".into()), Token::Punct('.')];
        tokens.starts_with(&console) && call(&tokens[2..], "log", Language::Node).is_some_and(end)
    }))
}

fn verdict(prints: bool) -> Inline {
    if prints { Inline::Filter } else { Inline::Runs }
}

/// The code after the option `letter`, when every option before it is one of `flags` or takes a
/// value (`values`). A long option, or any other, may load a file: None.
fn code<'a>(texts: &[&'a str], letter: char, flags: &str, values: &str) -> Option<&'a str> {
    let mut rest = texts.iter();
    while let Some(&text) = rest.next() {
        let letters = cluster(text)?;
        for (at, found) in letters.char_indices() {
            let value = &letters[at + 1..];
            if found == letter {
                return if value.is_empty() {
                    rest.next().copied()
                } else {
                    Some(value)
                };
            }
            if values.contains(found) {
                if value.is_empty() {
                    rest.next();
                }
                break;
            }
            if !flags.contains(found) {
                return None;
            }
        }
    }
    None
}

/// Whether nothing but `;` follows.
fn end(rest: &[Token]) -> bool {
    rest.iter().all(|token| *token == Token::Punct(';'))
}

/// After `name(arguments)` at the start of `tokens`, what follows.
fn call<'a>(tokens: &'a [Token], name: &str, language: Language) -> Option<&'a [Token]> {
    let [Token::Name(found), Token::Punct('('), rest @ ..] = tokens else {
        return None;
    };
    if found != name {
        return None;
    }
    if let [Token::Punct(')'), after @ ..] = rest {
        return Some(after);
    }
    match arguments(rest, language)? {
        [Token::Punct(')'), after @ ..] => Some(after),
        _ => None,
    }
}

/// After arguments separated by `,` (Python's may be `name=`), what follows.
fn arguments(mut tokens: &[Token], language: Language) -> Option<&[Token]> {
    loop {
        if language == Language::Python
            && let [Token::Name(_), Token::Punct('='), rest @ ..] = tokens
        {
            tokens = rest;
        }
        tokens = expression(tokens, language)?;
        match tokens {
            [Token::Punct(','), rest @ ..] => tokens = rest,
            _ => return Some(tokens),
        }
    }
}

/// After literals and names joined by `+`, what follows.
fn expression(mut tokens: &[Token], language: Language) -> Option<&[Token]> {
    loop {
        match tokens.first()? {
            Token::Literal => {}
            // A Ruby name that isn't a constant calls a method.
            Token::Name(name)
                if language == Language::Ruby && !name.starts_with(char::is_uppercase) =>
            {
                return None;
            }
            Token::Name(_) => {}
            Token::Punct(_) => return None,
        }
        tokens = &tokens[1..];
        match tokens {
            [Token::Punct('+'), rest @ ..] => tokens = rest,
            _ => return Some(tokens),
        }
    }
}

/// The tokens of `code`, or None for anything but plain strings, numbers, names and `( ) , + = ;
/// .`.
fn tokens(code: &str, language: Language) -> Option<Vec<Token>> {
    let chars: Vec<char> = code.chars().collect();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        match c {
            ' ' | '\t' => at += 1,
            '(' | ')' | ',' | '+' | '=' | ';' | '.' => {
                out.push(Token::Punct(c));
                at += 1;
            }
            '\'' | '"' => {
                at = string(&chars, at, language)?;
                out.push(Token::Literal);
            }
            c if c.is_ascii_digit() => {
                while chars
                    .get(at)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
                {
                    at += 1;
                }
                out.push(Token::Literal);
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = at;
                while chars
                    .get(at)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
                {
                    at += 1;
                }
                let name: String = chars[start..at].iter().collect();
                // Python's string prefixes, but never an f-string.
                let prefix = language == Language::Python
                    && matches!(chars.get(at), Some('\'' | '"'))
                    && name.chars().all(|c| "rRbBuU".contains(c))
                    && name.len() <= 2;
                if prefix {
                    at = string(&chars, at, language)?;
                    out.push(Token::Literal);
                } else {
                    out.push(Token::Name(name));
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Where the string that opens at `at` ends, past its quote, or None when it interpolates or is
/// triple-quoted.
fn string(chars: &[char], at: usize, language: Language) -> Option<usize> {
    let quote = chars[at];
    if chars.get(at + 1) == Some(&quote) && chars.get(at + 2) == Some(&quote) {
        return None;
    }
    let mut index = at + 1;
    loop {
        let c = *chars.get(index)?;
        match c {
            '\\' => index += 2,
            '\n' => return None,
            // Ruby's `"#{…}"`, `"#$x"` and `"#@x"` run code, unless it's a constant or one of
            // its predicates (`"#{RubyVM::YJIT.enabled?}"`).
            '#' if language == Language::Ruby && quote == '"' => match chars.get(index + 1) {
                Some('{') => index = constant_interpolation(chars, index + 2)?,
                Some('$' | '@') => return None,
                _ => index += 1,
            },
            _ if c == quote => return Some(index + 1),
            _ => index += 1,
        }
    }
}

/// Past the `}` of a Ruby interpolation whose body starts at `at`, when that body is a constant
/// (`RUBY_VERSION`, `RubyVM::YJIT`), optionally with one predicate method (`.enabled?`), which
/// takes no argument.
fn constant_interpolation(chars: &[char], at: usize) -> Option<usize> {
    let close = at + chars[at..].iter().position(|c| *c == '}')?;
    let body: String = chars[at..close].iter().collect();
    let (constant, predicate) = match body.split_once('.') {
        Some((constant, method)) => (constant, Some(method)),
        None => (body.as_str(), None),
    };
    let word = |text: &str| {
        !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    let constant_ok = constant
        .split("::")
        .all(|part| word(part) && part.starts_with(|c: char| c.is_ascii_uppercase()));
    let predicate_ok = predicate.is_none_or(|method| {
        method.strip_suffix('?').is_some_and(|name| {
            word(name) && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        })
    });
    (constant_ok && predicate_ok).then_some(close + 1)
}

#[cfg(test)]
#[path = "print_tests.rs"]
mod tests;
