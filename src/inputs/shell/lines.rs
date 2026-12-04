//! Checks on a whole line of shell: heredocs, hidden commands and subshells.

/// What a line's `<<` is.
#[derive(Debug, PartialEq)]
pub(super) enum Heredoc {
    None,
    /// A heredoc whose body ends at a line holding `tag`; `quoted` bodies are literal, and
    /// `strip_tabs` (`<<-`) allows tabs before the tag.
    Start {
        tag: String,
        quoted: bool,
        strip_tabs: bool,
    },
    /// Something cigen can't read: an unquoted `<< x >>` (a CircleCI parameter) or a `<<`
    /// without a word after it.
    Unclear,
}

/// The heredoc a line starts: an unquoted `<<WORD`, `<<-WORD` or `<<'WORD'` outside quotes
/// (`line` has its comment stripped). `<<<` is a here-string, not a heredoc.
pub(super) fn heredoc(line: &str) -> Heredoc {
    let chars: Vec<char> = line.chars().collect();
    let mut quote: Option<char> = None;
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        match quote {
            Some(open) if c == open => quote = None,
            Some('"') if c == '\\' => index += 1,
            Some(_) => {}
            None if c == '\\' => index += 1,
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == '<' && chars.get(index + 1) == Some(&'<') => {
                if chars.get(index + 2) == Some(&'<') {
                    index += 3;
                    continue;
                }
                return heredoc_after(&chars[index + 2..]);
            }
            None => {}
        }
        index += 1;
    }
    Heredoc::None
}

fn heredoc_after(rest: &[char]) -> Heredoc {
    let rest: String = rest.iter().collect();
    let (strip_tabs, rest) = match rest.strip_prefix('-') {
        Some(after) => (true, after),
        None => (false, rest.as_str()),
    };
    let rest = rest.trim_start();
    let quoted = rest.starts_with(['\'', '"', '\\']);
    let tag: String = rest
        .trim_start_matches(['\'', '"', '\\'])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
        .collect();
    let after_tag = rest
        .trim_start_matches(['\'', '"', '\\'])
        .get(tag.len()..)
        .unwrap_or("");
    if tag.is_empty() || after_tag.trim_start().starts_with(">>") {
        return Heredoc::Unclear;
    }
    Heredoc::Start {
        tag,
        quoted,
        strip_tabs,
    }
}

/// Whether a line hides a command where the reader doesn't look: a command substitution
/// inside `${…}` (`${X:-$(make)}`) or a process substitution (`<(make)`, `>(make)`).
pub(super) fn hides_a_command(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let mut quote: Option<char> = None;
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        let next = chars.get(index + 1).copied();
        match quote {
            Some('\'') if c == '\'' => quote = None,
            Some('\'') => {}
            Some('"') if c == '"' => quote = None,
            None if c == '\'' || c == '"' => quote = Some(c),
            None if (c == '<' || c == '>') && next == Some('(') => return true,
            _ if c == '$' && next == Some('{') => {
                let mut depth = 0;
                for (offset, inner) in chars[index + 1..].iter().enumerate() {
                    match inner {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        '`' => return true,
                        '(' if chars[index + offset] == '$' => return true,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                }
            }
            _ => {}
        }
        index += 1;
    }
    false
}

/// Whether a `cd` on this line might run in a subshell, so that it doesn't carry on: the line
/// has parentheses, a command substitution, a backtick, a pipe or a background `&`.
pub(super) fn may_run_in_a_subshell(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let mut quote: Option<char> = None;
    for (index, &c) in chars.iter().enumerate() {
        let previous = index.checked_sub(1).map(|i| chars[i]);
        let next = chars.get(index + 1).copied();
        match quote {
            Some('\'') if c == '\'' => quote = None,
            Some('\'') => {}
            Some('"') if c == '"' => quote = None,
            Some(_) if c == '`' || (c == '$' && next == Some('(')) => return true,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == '(' || c == ')' || c == '`' => return true,
            None if c == '|' && previous != Some('|') && next != Some('|') => return true,
            None if c == '&'
                && previous != Some('&')
                && next != Some('&')
                && previous != Some('>')
                && next != Some('>') =>
            {
                return true;
            }
            None => {}
        }
    }
    false
}

/// How many subshells a line opens (positive) or closes (negative), counting unquoted
/// parentheses that aren't part of `$(…)`.
pub(super) fn subshell_change(line: &str) -> i32 {
    let chars: Vec<char> = line.chars().collect();
    let mut quote: Option<char> = None;
    let mut substitutions = 0;
    let mut change = 0;
    for (index, &c) in chars.iter().enumerate() {
        let previous = index.checked_sub(1).map(|i| chars[i]);
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == '(' && previous == Some('$') => substitutions += 1,
            None if c == '(' => change += 1,
            None if c == ')' && substitutions > 0 => substitutions -= 1,
            None if c == ')' => change -= 1,
            None => {}
        }
    }
    change
}
