//! The regions a shell word holds whole: `$( )`, `${ }` (and `${{ }}`) and backticks, read with
//! the quotes, backslashes, comments and substitutions inside them as the shell reads them.

/// Copies a `$( )`, `${ }`, `${{ }}`, backtick region or a plain `$` starting at `start` into
/// `word`, whole, and returns the index after it; None when it never closes.
pub(super) fn region(chars: &[char], start: usize, word: &mut String) -> Option<usize> {
    let end = match (chars[start], chars.get(start + 1)) {
        ('`', _) => backtick_end(chars, start + 1)?,
        ('$', Some('(')) => group_end(chars, start + 2, '(', ')')?,
        ('$', Some('{')) => group_end(chars, start + 2, '{', '}')?,
        _ => {
            word.push(chars[start]);
            return Some(start + 1);
        }
    };
    word.extend(&chars[start..end]);
    Some(end)
}

/// Just past the backtick that closes one whose text starts at `at`: a backslash escapes the
/// character after it, so `` \` `` is a nested one.
fn backtick_end(chars: &[char], mut at: usize) -> Option<usize> {
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 2,
            '`' => return Some(at + 1),
            _ => at += 1,
        }
    }
    None
}

/// Just past the `close` that ends a group whose text starts at `at` (after `$(` or `${`),
/// reading quotes, backslashes and the substitutions inside it as the shell does, so a `)` in
/// quotes (`$(echo ')')`) doesn't end it.
pub(in crate::inputs) fn group_end(
    chars: &[char],
    mut at: usize,
    open: char,
    close: char,
) -> Option<usize> {
    let mut depth = 1;
    let mut quoted = false;
    let start = at;
    while at < chars.len() {
        let c = chars[at];
        // In a command (not `${ }`, where `#` is an operator), a `#` that starts a word starts a
        // comment, to the end of the line: a `)` or quote in it is text.
        let word_start = at == start
            || chars[at - 1].is_whitespace()
            || matches!(chars[at - 1], ';' | '(' | '&' | '|');
        if c == '#' && open == '(' && !quoted && word_start {
            at = (at..chars.len()).find(|&end| chars[end] == '\n')?;
            continue;
        }
        match c {
            '\\' => {
                at += 2;
                continue;
            }
            '\'' if !quoted => {
                at = (at + 1..chars.len()).find(|&end| chars[end] == '\'')?;
            }
            '"' => quoted = !quoted,
            '`' => {
                at = backtick_end(chars, at + 1)?;
                continue;
            }
            '$' if matches!(chars.get(at + 1), Some('(' | '{')) => {
                let (inner_open, inner_close) = if chars[at + 1] == '(' {
                    ('(', ')')
                } else {
                    ('{', '}')
                };
                at = group_end(chars, at + 2, inner_open, inner_close)?;
                continue;
            }
            _ if c == open && !quoted => depth += 1,
            _ if c == close && !quoted => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}
