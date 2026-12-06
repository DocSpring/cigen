//! The words of a step's raw text that may be in command position, read roughly and erring
//! towards more.

use once_cell::sync::Lazy;
use regex::Regex;

/// The words that may be in command position, erring towards more. Quotes, comments and
/// here-doc bodies are read when the text reads cleanly ([`quoted_words`]); otherwise every
/// quote is ignored. A `${{ }}` expression or a CircleCI `<< parameter >>` is one expanding
/// word.
pub(super) fn command_words(text: &str, subshell_pipes: bool) -> Vec<String> {
    let text = EXPRESSION.replace_all(text, "$${{}}");
    let text = CIRCLECI_PARAMETER.replace_all(&text, "$${{}}");
    let text = if subshell_pipes {
        mark_pipes(&text)
    } else {
        text.into_owned()
    };
    let words = quoted_words(&text).unwrap_or_else(|| blind_words(&text));
    let mut found = Vec::new();
    let mut at_start = true;
    // Whether the next word is a redirection's target
    let mut target = false;
    let mut after_prefix = false;
    for (word, after_separator) in words {
        if word == PIPE {
            // Each command of a pipeline runs in a subshell, where a move doesn't last.
            at_start = false;
            continue;
        }
        at_start |= after_separator;
        if !at_start {
            continue;
        }
        if target {
            target = false;
            continue;
        }
        if is_redirection(&word) {
            target = word.trim_start_matches(|c: char| c.is_ascii_digit()).len() <= 2;
            continue;
        }
        let assignment = word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        // `time -p`, `command -p`: their options come before the command.
        let option = after_prefix && word.starts_with('-');
        if assignment || option || KEYWORDS.contains(&word.as_str()) {
            after_prefix |= PREFIXES.contains(&word.as_str());
            continue;
        }
        found.push(word);
        at_start = false;
        after_prefix = false;
    }
    found
}

/// Stands for a single `|` between the commands of a pipeline, as a word of its own.
const PIPE: &str = "\u{3}";

/// `text` with each single `|` (not `||` or `|&`) as a [`PIPE`] word.
fn mark_pipes(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (index, c) in chars.iter().enumerate() {
        let before = index.checked_sub(1).map(|at| chars[at]);
        let after = chars.get(index + 1).copied();
        if *c == '|' && before != Some('|') && !matches!(after, Some('|' | '&')) {
            out.push(' ');
            out.push_str(PIPE);
            out.push(' ');
        } else {
            out.push(*c);
        }
    }
    out
}

/// A CircleCI parameter, which CircleCI writes into the script before it runs.
static CIRCLECI_PARAMETER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"<<\s*[A-Za-z][\w.-]*\s*>>").expect("a valid regex"));

/// A GitHub expression, which GitHub writes into the script before it runs.
static EXPRESSION: Lazy<Regex> = Lazy::new(|| Regex::new(r"\$\{\{.*?\}\}").expect("a valid regex"));

/// Words after which the next word is a command of this shell (`sudo` and `xargs` run a
/// program, never a builtin).
const KEYWORDS: &[&str] = &[
    "if", "then", "elif", "else", "while", "until", "do", "time", "command", "builtin", "exec",
    "{", "!",
];

/// Keywords whose options come before the command.
const PREFIXES: &[&str] = &["time", "command", "builtin", "exec"];

fn is_redirection(word: &str) -> bool {
    let rest = word.trim_start_matches(|c: char| c.is_ascii_digit());
    rest.starts_with(['<', '>']) || rest.starts_with("&>")
}

/// Whether `c` ends a word, and whether it starts a command after it.
fn splits(c: char) -> (bool, bool) {
    let blank = c == ' ' || c == '\t';
    let separator = !blank && (c.is_whitespace() || ";&|()".contains(c));
    (blank || separator, separator)
}

/// The words of `text`, split at blanks and at `;&|()`, each with whether a separator or a
/// line break came before it, with every quote read as a plain character.
fn blind_words(text: &str) -> Vec<(String, bool)> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut after_separator = true;
    for c in text.chars() {
        let (ends, separator) = splits(c);
        if ends {
            if !word.is_empty() {
                words.push((std::mem::take(&mut word), after_separator));
                after_separator = false;
            }
            after_separator |= separator;
        } else {
            word.push(c);
        }
    }
    if !word.is_empty() {
        words.push((word, after_separator));
    }
    words
}

/// [`blind_words`], reading quotes (a quoted region is part of its word), backslash escapes,
/// comments and here-doc bodies (skipped: data, or a script for another shell). None when a
/// quote never closes or a here-doc never ends, for the caller to read the text blind.
fn quoted_words(text: &str) -> Option<Vec<(String, bool)>> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut words = Vec::new();
    let mut word = String::new();
    let mut after_separator = true;
    let mut quote: Option<char> = None;
    // Here-docs started on this line: their delimiters, and whether `<<-` strips tabs
    let mut pending: Vec<(String, bool)> = Vec::new();
    let mut line_index = 0;
    while line_index < lines.len() {
        let chars: Vec<char> = lines[line_index].chars().collect();
        let mut index = 0;
        while index < chars.len() {
            let c = chars[index];
            index += 1;
            if let Some(open) = quote {
                word.push(c);
                if c == '\\' && open == '"' && index < chars.len() {
                    word.push(chars[index]);
                    index += 1;
                } else if c == open {
                    quote = None;
                }
                continue;
            }
            let (ends, separator) = splits(c);
            if ends {
                if !word.is_empty() {
                    words.push((std::mem::take(&mut word), after_separator));
                    after_separator = false;
                }
                after_separator |= separator;
                continue;
            }
            match c {
                '#' if word.is_empty() => break,
                '\\' => {
                    word.push(c);
                    if index < chars.len() {
                        word.push(chars[index]);
                        index += 1;
                    }
                    continue;
                }
                '\'' | '"' => quote = Some(c),
                '<' if chars.get(index) == Some(&'<') && chars.get(index + 1) != Some(&'<') => {
                    let strip = chars.get(index + 1) == Some(&'-');
                    index += 1 + usize::from(strip);
                    while chars.get(index).is_some_and(|c| *c == ' ' || *c == '\t') {
                        index += 1;
                    }
                    let start = index;
                    while chars
                        .get(index)
                        .is_some_and(|c| !splits(*c).0 && !"<>".contains(*c))
                    {
                        index += 1;
                    }
                    let delimiter: String = chars[start..index]
                        .iter()
                        .filter(|c| !"'\"\\".contains(**c))
                        .collect();
                    if delimiter.is_empty() {
                        return None;
                    }
                    pending.push((delimiter, strip));
                    continue;
                }
                _ => {}
            }
            word.push(c);
        }
        if let Some(open) = quote {
            word.push('\n');
            let _ = open;
        } else {
            if !word.is_empty() {
                words.push((std::mem::take(&mut word), after_separator));
            }
            after_separator = true;
        }
        line_index += 1;
        for (delimiter, strip) in std::mem::take(&mut pending) {
            loop {
                let line = lines.get(line_index)?;
                line_index += 1;
                let line = if strip {
                    line.trim_start_matches('\t')
                } else {
                    line
                };
                if line == delimiter {
                    break;
                }
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    Some(words)
}
