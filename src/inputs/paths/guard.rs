//! The first two layers of reading a step's moves, before any shell parsing: the step's text
//! normalized as the shell will see it, and a check on that raw text for anything that could
//! change directory. A step the check passes can't move, so how the tokenizer reads it never
//! decides a skip; one it doesn't pass is placed only if [`super::strict`] reads all of it.

use once_cell::sync::Lazy;
use regex::Regex;

/// A template (`<< pipeline.parameters.x >>`, or `<< parameters.x >>` in a cigen command on any
/// provider), replaced with a value before the shell runs, unless escaped as `\<<`.
static TEMPLATE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(^|[^\\])<<\s*(?:pipeline|parameters|matrix)\.[A-Za-z0-9_.-]+\s*>>")
        .expect("a valid regex")
});

/// `text` as the shell reads it: continued lines joined (outside single quotes), a template read
/// as a variable (its value is text cigen doesn't see), and, on CircleCI, the `\<<` it requires
/// for a here-doc read as the shell's `<<`.
pub(in crate::inputs) fn normalize(text: &str, circleci: bool) -> String {
    let text = TEMPLATE.replace_all(text, "${1}$${CIGEN_TEMPLATE}");
    let text = if circleci {
        text.replace("\\<<", "<<")
    } else {
        text.into_owned()
    };
    lines_joined(&text)
}

/// `text` with continued lines joined, outside single quotes.
pub(in crate::inputs) fn lines_joined(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut single = false;
    while let Some(c) = chars.next() {
        match c {
            '\'' => single = !single,
            '\\' if !single => match chars.peek() {
                Some('\n') => {
                    chars.next();
                    continue;
                }
                Some(&next) => {
                    out.push(c);
                    out.push(next);
                    chars.next();
                    continue;
                }
                None => {}
            },
            _ => {}
        }
        out.push(c);
    }
    out
}

/// `message` with each numbered template (`<<#2>>`, from the strict grammar) put back as `text`
/// wrote it, so a warning shows the step's own text.
pub(in crate::inputs) fn templates_restored(text: &str, message: &str) -> String {
    static NUMBERED: Lazy<Regex> = Lazy::new(|| Regex::new(r"<<#(\d+)>>").expect("a valid regex"));
    let written: Vec<&str> = TEMPLATE
        .captures_iter(text)
        .map(|found| found.get(0).map_or("", |all| all.as_str()))
        .map(|all| all.trim_start_matches(|c| c != '<'))
        .collect();
    NUMBERED
        .replace_all(message, |found: &regex::Captures| {
            let index: usize = found[1].parse().unwrap_or(usize::MAX);
            written.get(index).copied().unwrap_or("<< … >>").to_string()
        })
        .into_owned()
}

/// A word that changes directory, or runs text as a script in this shell, at a word boundary.
static MOVE_WORD: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)(?:^|[^a-z0-9_])(?:cd|pushd|popd|chdir|sl|set-location|push-location|pop-location|setcurrentdirectory|eval|source|iex|invoke-expression|call)(?:$|[^a-z0-9_])",
    )
    .expect("a valid regex")
});

/// Constructs that build or fetch the script's text: ANSI-C and locale quotes (where escapes
/// such as `\x63` turn into text), the script read from standard input, and Windows script
/// files. An escape outside them (`printf '\143d'`) becomes a command only through `eval`, a
/// substitution in the command word or a pipe into another shell, which the other checks catch
/// or which can't move this one. Sourcing with `.` is caught as a command word.
static INDIRECTION: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)\$'|\$"|/dev/stdin|/dev/fd|/proc/self/fd|\.(?:ps1|bat|cmd)(?:$|[^a-z0-9_])"#)
        .expect("a valid regex")
});

/// Programs whose options run them in another directory.
static DIRECTORY_PROGRAM: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:^|[^A-Za-z0-9_-])(?:env|make|gmake|git|pnpm|docker|podman)(?:$|[^A-Za-z0-9_-])")
        .expect("a valid regex")
});

/// Their directory options: `-C`, `-w` (alone or in a group of short options), and the long ones.
static DIRECTORY_OPTION: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:^|\s)(?:-[A-Za-z]*[Cw]|--directory|--dir|--chdir|--workdir|-execdir)")
        .expect("a valid regex")
});

/// Variables that decide where `cd`, `cd -`, `popd` and `~` go, set or read in.
static DIRECTORY_VARIABLE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"CDPATH|OLDPWD|DIRSTACK|(?:^|[^$\w{])(?:HOME|PWD)(?:$|[^\w}])")
        .expect("a valid regex")
});

/// Why the raw text may change directory, or None when it can't. With `subshell_pipes` (bash
/// and sh, without `lastpipe`), a command after a `|` runs in a subshell and isn't checked.
pub(in crate::inputs) fn may_change_directory(
    text: &str,
    subshell_pipes: bool,
) -> Option<&'static str> {
    // Quotes and backslashes split a word without changing it: `c'd'` is `cd`.
    let joined: String = text.chars().filter(|c| !"'\"\\".contains(*c)).collect();
    if MOVE_WORD.is_match(text) || MOVE_WORD.is_match(&joined) {
        return Some("a word that changes directory or runs a script");
    }
    if INDIRECTION.is_match(text) {
        return Some("a quote, escape or source that builds the script");
    }
    if DIRECTORY_PROGRAM.is_match(text) && DIRECTORY_OPTION.is_match(text) {
        return Some("a program's directory option");
    }
    if DIRECTORY_VARIABLE.is_match(text) {
        return Some("a variable that decides where `cd` goes");
    }
    if command_words(&super::strict::numbers_replaced(text), subshell_pipes)
        .iter()
        .any(|word| may_name_a_move(word))
    {
        return Some("a command word built by expansion");
    }
    None
}

/// The names a command word must not turn into.
const MOVE_NAMES: &[&str] = &[
    "cd", "pushd", "popd", "chdir", "eval", "source", ".", "sl", "iex", "call",
];

/// Whether a command word may become a name in [`MOVE_NAMES`]: an expansion with no `/` (it may
/// expand to anything), or a glob or brace that matches one.
fn may_name_a_move(word: &str) -> bool {
    if MOVE_NAMES.contains(&word) {
        return true;
    }
    if word.contains('/') {
        return false;
    }
    if word.contains(['$', '`']) {
        return true;
    }
    let plain: String = word.chars().filter(|c| !"'\"\\".contains(*c)).collect();
    if !plain.contains(['*', '?', '[', '{']) {
        return false;
    }
    braces(&plain)
        .iter()
        .any(|pattern| MOVE_NAMES.iter().any(|name| glob_matches(pattern, name)))
}

/// `word` with its outermost `{a,b}` groups expanded, one level (enough to tell whether a
/// group can spell a name).
fn braces(word: &str) -> Vec<String> {
    let (Some(open), Some(close)) = (word.find('{'), word.find('}')) else {
        return vec![word.to_string()];
    };
    if close < open {
        return vec![word.to_string()];
    }
    let (before, after) = (&word[..open], &word[close + 1..]);
    word[open + 1..close]
        .split(',')
        .flat_map(|choice| braces(&format!("{before}{choice}{after}")))
        .collect()
}

/// Whether a glob (`*`, `?`, `[…]`) matches `name`.
fn glob_matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    fn matches(p: &[char], n: &[char]) -> bool {
        match p.first() {
            None => n.is_empty(),
            Some('*') => (0..=n.len()).any(|skip| matches(&p[1..], &n[skip..])),
            Some('?') => !n.is_empty() && matches(&p[1..], &n[1..]),
            Some('[') => match (p.iter().position(|c| *c == ']'), n.first()) {
                (Some(end), Some(first)) => {
                    let set = &p[1..end];
                    let negated = matches!(set.first(), Some('!' | '^'));
                    // A negated set may match: err towards a match.
                    (negated || set.contains(first)) && matches(&p[end + 1..], &n[1..])
                }
                _ => false,
            },
            Some(c) => n.first() == Some(c) && matches(&p[1..], &n[1..]),
        }
    }
    matches(&pattern, &name)
}

mod words;
use words::command_words;

#[cfg(test)]
mod tests;
