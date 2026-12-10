//! What a shell script sources: `. <path>` and `source <path>` where the command starts.
//!
//! The path is read when it's a literal, or when it starts with the script's own directory
//! written one of the usual ways, quoted or not: `$(dirname "$0")`, `$(dirname -- "$0")`,
//! `${0%/*}`, the `BASH_SOURCE` forms of those, and any of them wrapped in
//! `$(cd <dir> && pwd)` or `$(realpath <dir>)` (`"$(cd "$(dirname "$0")/.." && pwd)"/lib.sh`).
//! A variable assigned one of those forms in the script (`ROOT_DIR="$(cd "$(dirname "$0")/.." &&
//! pwd)"`) stands for it later (`. "$ROOT_DIR/lib/env.sh"`). Anything else with a `$` or a
//! backquote isn't read.

use super::{Loads, from_working_directory, join};
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::BTreeMap;

/// Stands for the script's directory while a path is unwrapped.
const HERE: char = '\u{1}';

/// The script's directory, written directly (after quotes are removed).
static DIRNAME: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        r"\$\( ?dirname (?:-- )?(?:\$0|\$\{0\}|\$BASH_SOURCE|\$\{BASH_SOURCE(?:\[0\])?\}) ?\)",
        r"|`dirname (?:-- )?(?:\$0|\$\{BASH_SOURCE(?:\[0\])?\}|\$BASH_SOURCE)`",
        r"|\$\{0%/\*\}|\$\{BASH_SOURCE(?:\[0\])?%/\*\}",
    ))
    .expect("dirname pattern")
});

/// The script's own path with links resolved: `$(realpath "$0")`, `$(readlink -f "$0")`, and
/// the `BASH_SOURCE` forms (after quotes are removed).
static SCRIPT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"\$\( ?(?:realpath|readlink -[fe]) (?:-- )?(?:\$0|\$\{0\}|\$BASH_SOURCE|\$\{BASH_SOURCE(?:\[0\])?\}) ?\)",
    )
    .expect("script pattern")
});

/// A wrapper whose result is the same directory: `$(cd D && pwd)`, `$(realpath D)`.
static WRAPPED: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        r"\$\( ?cd (?:-P )?(?:-- )?(?P<cd>\x01[^ ;&|()$`]*) ?",
        r"(?:(?:&>|>|2>&1|2>|1>) ?/dev/null ?)*(?:2>&1 ?)*(?:&&|;) ?pwd(?: -P)? ?\)",
        r"|\$\( ?(?:realpath|readlink -f) (?:-- )?(?P<real>\x01[^ ;&|()$`]*) ?\)",
    ))
    .expect("wrapper pattern")
});

static ASSIGNMENT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^([A-Za-z_][A-Za-z0-9_]*)=(.*)$").expect("assignment pattern"));

pub(super) fn loads(dir: &str, text: &str, entry: Option<&str>) -> Loads {
    // Where `$0`'s directory may be: this file's, and the script's whose run sourced it.
    let mut heres = vec![dir];
    if let Some(entry) = entry
        && entry != dir
    {
        heres.push(entry);
    }
    let mut variables: BTreeMap<String, String> = BTreeMap::new();
    let mut found = Loads::default();
    for line in text.lines() {
        let words = words(line);
        let mut at_command = true;
        let mut i = 0;
        while i < words.len() {
            let word = words[i].as_str();
            if is_separator(word) {
                at_command = true;
            } else if at_command && is_prefix(word) {
                // `then`, `export`, `!`: the next word starts the command
            } else if at_command && let Some(caps) = ASSIGNMENT.captures(word) {
                match here_relative(&caps[2], &variables) {
                    Some(path) => variables.insert(caps[1].to_string(), path),
                    None => variables.remove(&caps[1]),
                };
            } else if at_command && (word == "." || word == "source") {
                if let Some(path) = words.get(i + 1) {
                    resolve(path, &heres, &variables, &mut found);
                }
                at_command = false;
            } else {
                at_command = false;
            }
            i += 1;
        }
    }
    found
}

/// The project paths a sourced `word` may name, into `found`: a path from the working directory
/// goes in `cwd` as well, for the job's own working directories.
fn resolve(word: &str, heres: &[&str], variables: &BTreeMap<String, String>, found: &mut Loads) {
    if let Some(path) = here_relative(word, variables) {
        found
            .paths
            .extend(heres.iter().filter_map(|here| join(here, &path)));
        return;
    }
    let path = unquoted(word);
    if path.contains(['$', '`', '*', '?', '[', '~']) || path.starts_with('/') {
        return;
    }
    // A relative path is found from the working directory (or `PATH`, for a bare name): the
    // project root, where CI runs, and each directory down to the script's own count.
    found.paths.extend(from_working_directory(heres[0], &path));
    found.cwd.push(path);
}

/// `word` as a path from the script's directory, when it starts with that directory written one
/// of the ways this module reads: `$(dirname "$0")/../lib.sh` is `../lib.sh`.
fn here_relative(word: &str, variables: &BTreeMap<String, String>) -> Option<String> {
    let mut text = unquoted(word);
    for (name, path) in variables {
        for written in [format!("${{{name}}}"), format!("${name}")] {
            if let Some(rest) = text.strip_prefix(&written)
                && !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            {
                text = format!("{HERE}/{path}{rest}");
            }
        }
    }
    // `$(realpath "$0")` names the script as `$0` does, but with links resolved: its directory is
    // the script's as well (the link's target's, which a link to the script reads the same).
    let text = SCRIPT.replace_all(&text, "$$0").into_owned();
    let mut text = DIRNAME.replace_all(&text, HERE.to_string()).into_owned();
    loop {
        let next = WRAPPED
            .replace_all(&text, |caps: &regex::Captures| {
                caps.name("cd")
                    .or_else(|| caps.name("real"))
                    .map_or(String::new(), |m| m.as_str().to_string())
            })
            .into_owned();
        if next == text {
            break;
        }
        text = next;
    }
    let rest = text.strip_prefix(HERE)?;
    if rest.contains([HERE, '$', '`', '*', '?', '[']) || !(rest.is_empty() || rest.starts_with('/'))
    {
        return None;
    }
    let rest = rest.trim_start_matches('/');
    Some(if rest.is_empty() {
        ".".into()
    } else {
        rest.into()
    })
}

/// The shell words of one line, outside comments: quotes left in, `$( )`, `${ }` and backquotes
/// held together, and `;`, `&&`, `||`, `|`, `&`, `(` and `)` words of their own.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0usize;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            word.push(c);
            if c == q && !(q == '"' && word.ends_with("\\\"") && !word.ends_with("\\\\\"")) {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' | '`' => {
                quote = Some(c);
                word.push(c);
            }
            '$' if matches!(chars.peek(), Some('(' | '{')) => {
                depth += 1;
                word.push(c);
                word.push(chars.next().unwrap_or_default());
            }
            ')' | '}' if depth > 0 => {
                depth -= 1;
                word.push(c);
            }
            '(' if depth > 0 => {
                depth += 1;
                word.push(c);
            }
            _ if depth > 0 => word.push(c),
            '#' if word.is_empty() => break,
            ' ' | '\t' => flush(&mut words, &mut word),
            ';' | '&' | '|' | '(' | ')' => {
                flush(&mut words, &mut word);
                let mut separator = c.to_string();
                if matches!(c, '&' | '|') && chars.peek() == Some(&c) {
                    separator.push(chars.next().unwrap_or_default());
                }
                words.push(separator);
            }
            _ => word.push(c),
        }
    }
    flush(&mut words, &mut word);
    words
}

fn flush(words: &mut Vec<String>, word: &mut String) {
    if !word.is_empty() {
        words.push(std::mem::take(word));
    }
}

fn is_separator(word: &str) -> bool {
    matches!(word, ";" | "&" | "&&" | "|" | "||" | "(" | ")" | "{" | "}")
}

/// Words after which the next word still starts the command.
fn is_prefix(word: &str) -> bool {
    matches!(
        word,
        "then"
            | "do"
            | "else"
            | "elif"
            | "if"
            | "while"
            | "until"
            | "!"
            | "export"
            | "readonly"
            | "local"
            | "declare"
            | "typeset"
    )
}

/// `word` with its quotes taken out and runs of spaces made one, as the patterns expect.
fn unquoted(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    for c in word.chars() {
        match c {
            '"' | '\'' => {}
            ' ' | '\t' if out.ends_with(' ') => {}
            '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}
