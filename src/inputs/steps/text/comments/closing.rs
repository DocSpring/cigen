//! Where each quoted, substituted or arithmetic part of a script ends, for the comment reader:
//! the text inside one is copied whole. None when it never ends.

pub(super) fn find(chars: &[char], from: usize, end: impl Fn(char) -> bool) -> Option<usize> {
    (from..chars.len()).find(|&at| end(chars[at]))
}

/// Where the double-quoted string starting at `from` ends: its closing `"`, past the
/// substitutions inside it, which may hold quotes of their own (`"$(echo "a")"`).
pub(super) fn closing_double_quote(chars: &[char], from: usize) -> Option<usize> {
    let mut at = from;
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 1,
            '"' => return Some(at),
            '`' => at = closing_backtick(chars, at + 1)?,
            '$' => match chars.get(at + 1) {
                Some('{') => at = closing_brace(chars, at + 2)?,
                Some('(') if chars.get(at + 2) == Some(&'(') => {
                    at = closing_arithmetic(chars, at + 3, '(', ')')?;
                }
                Some('(') => at = closing_substitution(chars, at + 2)?,
                _ => {}
            },
            _ => {}
        }
        at += 1;
    }
    None
}

/// Where the `$'` quote whose body starts at `from` ends: its closing `'`, past `\'`.
pub(super) fn closing_ansi_quote(chars: &[char], from: usize) -> Option<usize> {
    let mut at = from;
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 2,
            '\'' => return Some(at),
            _ => at += 1,
        }
    }
    None
}

/// Where the backtick substitution whose body starts at `from` ends: the next backtick a
/// backslash doesn't escape.
pub(super) fn closing_backtick(chars: &[char], from: usize) -> Option<usize> {
    let mut at = from;
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 2,
            '`' => return Some(at),
            _ => at += 1,
        }
    }
    None
}

/// Where the arithmetic whose body starts at `from` ends: the `close` that closes it, twice for
/// `((`, counting `open` and `close` inside.
pub(super) fn closing_arithmetic(
    chars: &[char],
    from: usize,
    open: char,
    close: char,
) -> Option<usize> {
    let needed = if open == '(' { 2 } else { 1 };
    let mut depth = 0usize;
    let mut at = from;
    while at < chars.len() {
        let c = chars[at];
        if c == open {
            depth += 1;
        } else if c == close {
            if depth == 0 {
                if needed == 1 {
                    return Some(at);
                }
                return (chars.get(at + 1) == Some(&close)).then_some(at + 1);
            }
            depth -= 1;
        }
        at += 1;
    }
    None
}

/// Where the `$(` substitution whose body starts at `from` ends: its closing `)`, past quotes,
/// nested substitutions and the comments inside it. A `case` inside (whose patterns end in `)`)
/// leaves the reading unsure.
fn closing_substitution(chars: &[char], from: usize) -> Option<usize> {
    let mut depth = 1;
    let mut at = from;
    let mut word_start = true;
    while at < chars.len() {
        let c = chars[at];
        match c {
            '\\' => at += 1,
            '\'' => at = find(chars, at + 1, |c| c == '\'')?,
            '"' => at = closing_double_quote(chars, at + 1)?,
            '`' => at = closing_backtick(chars, at + 1)?,
            '#' if word_start => {
                at = find(chars, at, |c| c == '\n')?;
                word_start = true;
                continue;
            }
            'c' if word_start && chars[at..].starts_with(&['c', 'a', 's', 'e']) => return None,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        word_start = c.is_whitespace() || ";&|()<>".contains(c);
        at += 1;
    }
    None
}

/// Where the `${` whose name starts at `from` ends: its closing `}`, past quotes and nested
/// braces inside.
pub(super) fn closing_brace(chars: &[char], from: usize) -> Option<usize> {
    let mut depth = 1;
    let mut at = from;
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 1,
            '\'' => at = find(chars, at + 1, |c| c == '\'')?,
            '"' => at = closing_double_quote(chars, at + 1)?,
            // A substitution in a default (`${x:-$(echo })}`) may hold a `}` of its own.
            '`' => at = closing_backtick(chars, at + 1)?,
            '$' if chars.get(at + 1) == Some(&'(') => {
                at = match chars.get(at + 2) {
                    Some('(') => closing_arithmetic(chars, at + 3, '(', ')')?,
                    _ => closing_substitution(chars, at + 2)?,
                };
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}
