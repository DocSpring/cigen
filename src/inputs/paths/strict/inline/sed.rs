//! `sed`, read positively: a script of addresses and the commands `p`, `d`, `q`, `Q`, `=`, `n`,
//! `N`, `P`, `D`, `y`, `{ }`, `!`, and `s` with the flags `g`, `p`, `i`, `I`, `m`, `M` or a
//! number, only filters its input. `w`, `W`, `e`, `r`, `R`, any other command or flag, a script
//! file (`-f`) or an option cigen doesn't know runs or reads what cigen can't see. `-i` makes a
//! filter a write to the files it names.

use super::{Inline, cluster};

/// Short options that take no value.
const FLAGS: &str = "nErsuz";

/// Long options that take no value.
const LONG_FLAGS: &[&str] = &[
    "--quiet",
    "--silent",
    "--regexp-extended",
    "--separate",
    "--unbuffered",
    "--null-data",
    "--posix",
    "--debug",
    "--sandbox",
];

/// What `sed` with `texts` (its arguments) does.
pub(super) fn read(texts: &[&str]) -> Inline {
    let mut scripts = Vec::new();
    let mut in_place = false;
    let mut operands = Vec::new();
    let mut rest = texts.iter();
    let mut options = true;
    while let Some(&text) = rest.next() {
        if !options || text == "-" || !text.starts_with('-') {
            operands.push(text);
            continue;
        }
        if text == "--" {
            options = false;
        } else if let Some(long) = text.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(n, v)| (n, Some(v)));
            match (name, value) {
                ("expression", Some(script)) => scripts.push(script),
                ("expression", None) => match rest.next() {
                    Some(script) => scripts.push(script),
                    None => return Inline::Runs,
                },
                ("in-place", _) => in_place = true,
                ("line-length", Some(_)) => {}
                ("line-length", None) => {
                    rest.next();
                }
                _ if value.is_none() && LONG_FLAGS.contains(&text) => {}
                _ => return Inline::Runs,
            }
        } else {
            let letters = cluster(text).unwrap_or_default();
            for (at, letter) in letters.char_indices() {
                let value = &letters[at + 1..];
                match letter {
                    _ if FLAGS.contains(letter) => continue,
                    // GNU takes the rest of the cluster as the backup suffix (`-ie` keeps `e`).
                    'i' => in_place = true,
                    'e' if value.is_empty() => match rest.next() {
                        Some(script) => scripts.push(script),
                        None => return Inline::Runs,
                    },
                    'e' => scripts.push(value),
                    'l' if value.is_empty() => {
                        rest.next();
                    }
                    'l' => {}
                    _ => return Inline::Runs,
                }
                break;
            }
        }
    }
    if scripts.is_empty() {
        if operands.is_empty() {
            return Inline::Runs;
        }
        scripts.push(operands.remove(0));
    }
    // GNU joins the `-e` scripts with newlines.
    if !filters(&scripts.join("\n")) {
        Inline::Runs
    } else if in_place {
        Inline::Writes
    } else {
        Inline::Filter
    }
}

/// Whether `script` holds only the filter commands.
fn filters(script: &str) -> bool {
    let mut chars: Vec<char> = script.chars().collect();
    chars.push('\n');
    let mut at = 0;
    let mut depth = 0usize;
    loop {
        while at < chars.len() && matches!(chars[at], ' ' | '\t' | '\n' | ';') {
            at += 1;
        }
        if at == chars.len() {
            return depth == 0;
        }
        let Some(next) = addresses(&chars, at) else {
            return false;
        };
        at = skip_blanks(&chars, next);
        if chars[at] == '!' {
            at = skip_blanks(&chars, at + 1);
        }
        let command = chars[at];
        at += 1;
        match command {
            '{' => {
                depth += 1;
                continue;
            }
            '}' => {
                let Some(less) = depth.checked_sub(1) else {
                    return false;
                };
                depth = less;
            }
            'p' | 'd' | 'n' | 'N' | 'P' | 'D' | '=' => {}
            'q' | 'Q' => {
                while chars[at].is_ascii_digit() {
                    at += 1;
                }
            }
            's' | 'y' => {
                let delimiter = chars[at];
                if matches!(delimiter, '\n' | '\\') {
                    return false;
                }
                let Some(end) = part(&chars, at + 1, delimiter, true) else {
                    return false;
                };
                let Some(end) = part(&chars, end, delimiter, false) else {
                    return false;
                };
                at = end;
                if command == 's' {
                    while "gpiImM0123456789".contains(chars[at]) {
                        at += 1;
                    }
                }
            }
            _ => return false,
        }
        at = skip_blanks(&chars, at);
        if !matches!(chars[at], ';' | '\n' | '}') {
            return false;
        }
    }
}

/// Where the blanks from `at` end.
fn skip_blanks(chars: &[char], mut at: usize) -> usize {
    while matches!(chars[at], ' ' | '\t') {
        at += 1;
    }
    at
}

/// Where the addresses from `at` end: none, one, or two separated by `,` (the second may be
/// `+N` or `~N`).
fn addresses(chars: &[char], at: usize) -> Option<usize> {
    let at = address(chars, at)?;
    if chars[at] != ',' {
        return Some(at);
    }
    let next = skip_blanks(chars, at + 1);
    if matches!(chars[next], '+' | '~') {
        let mut end = next + 1;
        while chars[end].is_ascii_digit() {
            end += 1;
        }
        return (end > next + 1).then_some(end);
    }
    let end = address(chars, next)?;
    (end > next).then_some(end)
}

/// Where the address at `at` ends: a line number (`first~step` too), `$`, `/regex/` or
/// `\cregexc` with the flags `I` and `M`, or nothing.
fn address(chars: &[char], mut at: usize) -> Option<usize> {
    match chars[at] {
        '$' => Some(at + 1),
        c if c.is_ascii_digit() => {
            while chars[at].is_ascii_digit() || chars[at] == '~' {
                at += 1;
            }
            Some(at)
        }
        '/' | '\\' => {
            let delimiter = if chars[at] == '\\' {
                at += 1;
                chars[at]
            } else {
                '/'
            };
            if matches!(delimiter, '\n' | '\\') {
                return None;
            }
            let mut end = part(chars, at + 1, delimiter, true)?;
            while matches!(chars[end], 'I' | 'M') {
                end += 1;
            }
            Some(end)
        }
        _ => Some(at),
    }
}

/// Where the part of a command that starts at `at` and ends at `delimiter` ends, past the
/// delimiter: a backslash takes the next character. In a regular expression (`regex`), a bracket
/// expression that holds the delimiter, a backslash or a newline is refused, since sed's reading
/// of it may differ from cigen's.
fn part(chars: &[char], mut at: usize, delimiter: char, regex: bool) -> Option<usize> {
    loop {
        let c = *chars.get(at)?;
        // The newline added after the script ends every part.
        if at + 1 == chars.len() {
            return None;
        }
        match c {
            _ if c == delimiter => return Some(at + 1),
            '\\' => at += 2,
            '\n' if regex => return None,
            '[' if regex => at = bracket(chars, at + 1, delimiter)?,
            _ => at += 1,
        }
    }
}

/// Where the bracket expression whose text starts at `at` ends, past its `]`.
fn bracket(chars: &[char], mut at: usize, delimiter: char) -> Option<usize> {
    if chars.get(at) == Some(&'^') {
        at += 1;
    }
    if chars.get(at) == Some(&']') {
        at += 1;
    }
    loop {
        let c = *chars.get(at)?;
        match c {
            ']' => return Some(at + 1),
            '\\' | '\n' => return None,
            _ if c == delimiter => return None,
            '[' if matches!(chars.get(at + 1), Some(':' | '.' | '=')) => {
                let close = chars[at + 1];
                let end = (at + 2..chars.len().saturating_sub(1))
                    .find(|&i| chars[i] == close && chars[i + 1] == ']')?;
                if chars[at..end].contains(&delimiter) {
                    return None;
                }
                at = end + 2;
            }
            _ => at += 1,
        }
    }
}

#[cfg(test)]
#[path = "sed_tests.rs"]
mod tests;
