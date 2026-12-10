//! A command's words as the move reader needs them: where a backquote substitution is open, and
//! whether a binary file's command is noise.

/// For each word of `words`, whether a backquote substitution is open before it. An escaped
/// backquote and one inside single quotes aren't substitutions (#556 round 11); a single quote
/// inside double quotes is a character.
pub(super) fn open_backquotes(words: &[&str]) -> Vec<bool> {
    let (mut open, mut quoted, mut doubled) = (false, false, false);
    let mut before = Vec::with_capacity(words.len() + 1);
    for word in words {
        before.push(open);
        let mut chars = word.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' if !quoted => {
                    chars.next();
                }
                '\'' if !doubled => quoted = !quoted,
                '"' if !quoted => doubled = !doubled,
                '`' if !quoted => open = !open,
                _ => {}
            }
        }
    }
    before.push(open);
    before
}

/// `command` without its comment: from a `#` that starts a word.
pub(super) fn uncommented(command: &str) -> &str {
    let mut last = ' ';
    for (at, c) in command.char_indices() {
        if c == '#' && last.is_whitespace() {
            return &command[..at];
        }
        last = c;
    }
    command
}

/// Whether `command` holds control characters or U+FFFD: a binary file's bytes.
pub(super) fn noisy(command: &str) -> bool {
    (command.chars()).any(|c| c == '\u{fffd}' || (c.is_control() && !matches!(c, '\t' | '\r')))
}
