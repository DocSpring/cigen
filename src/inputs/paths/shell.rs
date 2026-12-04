//! Splitting a step's script into shell words the way the shell would, closely enough to find
//! where `cd` goes: quotes removed and joined to what's beside them, `$( )`, backticks and
//! `${ }` kept whole, and the operators that decide whether a `cd` lasts kept as words of their
//! own.

/// Separator words [`shell_tokens`] gives: `;` for `;` and a newline, `&&`, `||`, `|` for a
/// pipe, `&` for a list sent to the background, and a subshell's `(` and `)`.
pub(super) const SEPARATORS: &[&str] = &[";", "&&", "||", "|", "&", "(", ")"];

/// `text` as shell words. Quotes are removed (`"$DIR"/a` is `$DIR/a`; `"a b"` is one word), a
/// backslash keeps the next character, and `$( )`, `${ }` (and `${{ }}`) and backticks stay
/// whole, with any quotes inside them. With `windows` (PowerShell or cmd), a backslash is a path
/// separator, written `/`, and a backtick is an ordinary character.
pub(in crate::inputs) fn shell_tokens(text: &str, windows: bool) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut index = 0;
    let finish = |word: &mut String, in_word: &mut bool, tokens: &mut Vec<String>| {
        if *in_word {
            tokens.push(std::mem::take(word));
            *in_word = false;
        }
    };
    let separator = |tokens: &mut Vec<String>, separator: &str| {
        // Runs of `;` (blank lines, `;` after a newline) are one.
        if separator != ";" || tokens.last().is_some_and(|last| last != ";") {
            tokens.push(separator.to_string());
        }
    };
    while index < chars.len() {
        let c = chars[index];
        let next = chars.get(index + 1).copied();
        match c {
            '\'' => {
                in_word = true;
                index += 1;
                while index < chars.len() && chars[index] != '\'' {
                    word.push(path_char(chars[index], windows));
                    index += 1;
                }
            }
            '"' => {
                in_word = true;
                index += 1;
                while index < chars.len() && chars[index] != '"' {
                    if chars[index] == '\\' && !windows && index + 1 < chars.len() {
                        index += 1;
                    } else if chars[index] == '$' || (chars[index] == '`' && !windows) {
                        index = region(&chars, index, &mut word);
                        continue;
                    }
                    word.push(path_char(chars[index], windows));
                    index += 1;
                }
            }
            '\\' if windows => {
                in_word = true;
                word.push('/');
            }
            // A backslash before a newline continues the line.
            '\\' if next == Some('\n') => index += 1,
            '\\' => {
                in_word = true;
                if let Some(next) = next {
                    word.push(next);
                    index += 1;
                }
            }
            // A comment, where a word would start, runs to the end of the line.
            '#' if !in_word => {
                while index + 1 < chars.len() && chars[index + 1] != '\n' {
                    index += 1;
                }
            }
            '$' => {
                in_word = true;
                index = region(&chars, index, &mut word);
                continue;
            }
            '`' if !windows => {
                in_word = true;
                index = region(&chars, index, &mut word);
                continue;
            }
            // A redirection (`2>&1`, `>&2`, `&>log`) is part of a word.
            '&' if word.ends_with(['>', '<']) || next == Some('>') => {
                in_word = true;
                word.push(c);
            }
            '&' | '|' if next == Some(c) => {
                finish(&mut word, &mut in_word, &mut tokens);
                separator(&mut tokens, if c == '&' { "&&" } else { "||" });
                index += 1;
            }
            '&' | '|' => {
                finish(&mut word, &mut in_word, &mut tokens);
                separator(&mut tokens, if c == '&' { "&" } else { "|" });
            }
            ';' | '\n' => {
                finish(&mut word, &mut in_word, &mut tokens);
                separator(&mut tokens, ";");
            }
            '(' | ')' => {
                finish(&mut word, &mut in_word, &mut tokens);
                tokens.push(c.to_string());
            }
            c if c.is_whitespace() => finish(&mut word, &mut in_word, &mut tokens),
            c => {
                in_word = true;
                word.push(c);
            }
        }
        index += 1;
    }
    finish(&mut word, &mut in_word, &mut tokens);
    tokens
}

fn path_char(c: char, windows: bool) -> char {
    if windows && c == '\\' { '/' } else { c }
}

/// Copies a `$( )`, `${ }`, `${{ }}`, backtick region or a plain `$` starting at `start` into
/// `word`, whole, and returns the index after it.
fn region(chars: &[char], start: usize, word: &mut String) -> usize {
    let (open, close) = match (chars[start], chars.get(start + 1)) {
        ('`', _) => ('`', '`'),
        ('$', Some('(')) => ('(', ')'),
        ('$', Some('{')) => ('{', '}'),
        _ => {
            word.push(chars[start]);
            return start + 1;
        }
    };
    let mut index = start;
    let mut depth = 0;
    while index < chars.len() {
        let c = chars[index];
        word.push(c);
        if open == '`' {
            if c == '`' && index > start {
                return index + 1;
            }
        } else if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return index + 1;
            }
        }
        index += 1;
    }
    index
}

/// A value such as a `working-directory`, as one word without its quotes.
pub(in crate::inputs) fn unquote(text: &str, windows: bool) -> String {
    shell_tokens(text, windows)
        .into_iter()
        .filter(|token| !SEPARATORS.contains(&token.as_str()))
        .collect::<Vec<_>>()
        .join(" ")
}
