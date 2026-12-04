//! Splitting a step's script into shell words the way the shell would, closely enough to find
//! where `cd` goes: quotes removed and joined to what's beside them, `$( )`, backticks and
//! `${ }` kept whole.

use super::ROOT;

/// `text` as shell words, with `;`, `|`, `&` and newlines outside quotes as a `;` word of their
/// own. Quotes are removed (`"$DIR"/a` is `$DIR/a`; `"a b"` is one word), a backslash keeps the
/// next character, and `$( )`, `${ }` (and `${{ }}`) and backticks stay whole, with any quotes
/// inside them. A subshell's parentheses are dropped.
pub(in crate::inputs) fn shell_tokens(text: &str) -> Vec<String> {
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
    while index < chars.len() {
        let c = chars[index];
        match c {
            '\'' => {
                in_word = true;
                index += 1;
                while index < chars.len() && chars[index] != '\'' {
                    word.push(chars[index]);
                    index += 1;
                }
            }
            '"' => {
                in_word = true;
                index += 1;
                while index < chars.len() && chars[index] != '"' {
                    if chars[index] == '\\' && index + 1 < chars.len() {
                        index += 1;
                    } else if chars[index] == '$' || chars[index] == '`' {
                        index = region(&chars, index, &mut word);
                        continue;
                    }
                    word.push(chars[index]);
                    index += 1;
                }
            }
            '\\' => {
                in_word = true;
                if let Some(next) = chars.get(index + 1) {
                    if *next != '\n' {
                        word.push(*next);
                    }
                    index += 1;
                }
            }
            '$' | '`' => {
                in_word = true;
                index = region(&chars, index, &mut word);
                continue;
            }
            ';' | '|' | '&' | '\n' => {
                finish(&mut word, &mut in_word, &mut tokens);
                if tokens.last().is_none_or(|last| last != ";") {
                    tokens.push(";".to_string());
                }
            }
            '(' | ')' => finish(&mut word, &mut in_word, &mut tokens),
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
pub(in crate::inputs) fn unquote(text: &str) -> String {
    shell_tokens(text).join(" ")
}

/// What each `cd` and `pushd` in `tokens` moves to, in order. Flags (`cd -P`) are skipped; a bare
/// `cd` moves home (`~`); `cd -` moves back to a directory already counted, so it adds nothing;
/// `cd "$(git rev-parse --show-toplevel)"` moves to the root.
pub(in crate::inputs) fn cd_targets(tokens: &[String]) -> Vec<String> {
    let mut targets = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if !matches!(token.as_str(), "cd" | "pushd") {
            continue;
        }
        let target = tokens[index + 1..]
            .iter()
            .find(|token| !(token.starts_with('-') && token.as_str() != "-"));
        match target.map(String::as_str) {
            None | Some(";") => targets.push("~".to_string()),
            Some("-") => {}
            Some("$(git rev-parse --show-toplevel)") => targets.push(ROOT.to_string()),
            Some(target) => targets.push(target.to_string()),
        }
    }
    targets
}
