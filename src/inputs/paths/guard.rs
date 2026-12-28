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
    super::strict::env_file_shapes(&lines_joined(&text))
}

/// `text` with continued lines joined where the shell joins them: outside single quotes and
/// comments (#794). It follows double quotes (where `'` is plain and `\"` and `\\` escape), and
/// command substitutions (`$(…)`, `` `…` ``), which quote afresh. At text it doesn't model (an
/// ANSI-C `$'…'`, a `${…}` with a quote, escape or expansion inside, a here-doc, a `case` in a
/// substitution, whose `)` it can't pair, or a quote left open) it stops joining for the rest of
/// the text, which the strict grammar then refuses as before: joining inside real single quotes
/// would read a path the shell doesn't.
pub(in crate::inputs) fn lines_joined(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut stack = vec![Quoting::Unquoted];
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let next = chars.get(i + 1).copied();
        let top = *stack.last().unwrap_or(&Quoting::Unquoted);
        if c == '\\' {
            match next {
                Some('\n') => {}
                Some(escaped) => {
                    out.push(c);
                    out.push(escaped);
                }
                None => out.push(c),
            }
            i += 2;
            continue;
        }
        if c == '$' && next == Some('{') {
            let Some(end) = plain_braces(&chars, i) else {
                out.extend(&chars[i..]);
                return out;
            };
            out.extend(&chars[i..end]);
            i = end;
            continue;
        }
        if top == Quoting::Double {
            match (c, next) {
                ('"', _) => {
                    stack.pop();
                }
                ('$', Some('(')) => {
                    out.push(c);
                    i += 1;
                    stack.push(Quoting::Substitution(0));
                }
                ('`', _) => stack.push(Quoting::Backtick),
                _ => {}
            }
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let word_start = out
            .chars()
            .last()
            .is_none_or(|last| last.is_whitespace() || ";&|()<>`".contains(last));
        let unmodelled = match (c, next) {
            ('$', Some('\'')) => true,
            ('<', Some('<')) => chars.get(i + 2) != Some(&'<'),
            ('c', _) => {
                matches!(top, Quoting::Substitution(_))
                    && word_start
                    && chars[i..].starts_with(&['c', 'a', 's', 'e'])
                    && chars.get(i + 4).is_none_or(|after| after.is_whitespace())
            }
            _ => false,
        };
        if unmodelled {
            out.extend(&chars[i..]);
            return out;
        }
        match (c, next) {
            ('\'', _) => {
                let Some(close) = chars[i + 1..].iter().position(|&q| q == '\'') else {
                    out.extend(&chars[i..]);
                    return out;
                };
                let end = i + 1 + close + 1;
                out.extend(&chars[i..end]);
                i = end;
                continue;
            }
            ('#', _) if word_start => {
                let end = chars[i..]
                    .iter()
                    .position(|&n| n == '\n')
                    .map_or(chars.len(), |at| i + at);
                out.extend(&chars[i..end]);
                i = end;
                continue;
            }
            ('<', Some('<')) => {
                out.push_str("<<<");
                i += 3;
                continue;
            }
            ('"', _) => stack.push(Quoting::Double),
            ('$', Some('(')) => {
                out.push(c);
                i += 1;
                stack.push(Quoting::Substitution(0));
            }
            ('`', _) if top == Quoting::Backtick => {
                stack.pop();
            }
            ('`', _) => stack.push(Quoting::Backtick),
            ('(', _) => {
                if let Some(Quoting::Substitution(depth)) = stack.last_mut() {
                    *depth += 1;
                }
            }
            (')', _) => match stack.last_mut() {
                Some(Quoting::Substitution(0)) => {
                    stack.pop();
                }
                Some(Quoting::Substitution(depth)) => *depth -= 1,
                _ => {}
            },
            _ => {}
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Where the `${…}` that opens at `at` ends, just past its `}`, when the joiner can step over it:
/// None when it holds a quote, a backslash, a `$` or a backtick, which the joiner doesn't model,
/// or never closes.
fn plain_braces(chars: &[char], at: usize) -> Option<usize> {
    let close = chars.get(at + 2..)?.iter().position(|&c| c == '}')?;
    let inside = &chars[at + 2..at + 2 + close];
    (!inside.iter().any(|c| "'\"\\$`{".contains(*c))).then_some(at + 2 + close + 1)
}

/// Where [`lines_joined`] is in the text: what quotes it, innermost last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quoting {
    Unquoted,
    Double,
    /// In `$(…)`, with the count of `(` opened inside it and not closed yet.
    Substitution(usize),
    Backtick,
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

/// A word that changes directory, or runs text as a script in this shell, where the shell may
/// read it as a whole command word (#941). Before it: the start, a blank, an operator or
/// grouping character, a quote, `=` or `<`, a `/` (`x/cd` runs a program by that name), a
/// backslash (`\cd` skips aliases) or a comma (`{,cd}`). After it: the end, a blank, an
/// operator, a closing bracket, a quote, a redirection (`cd>/dev/null`), `(` (PowerShell's
/// `iex(…)`), a backslash (a continued line), or a comma or `{` (brace expansion, `{cd,x}`). A
/// `-` or `.` on either side makes it part of a longer word (`my-cd-tool`, `cd.sh`), and so
/// does a `/` after it (`/opt/source/x`).
static MOVE_WORD: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        r#"(?i)(?:^|[\s;&|(){}`!"'=</\\,])"#,
        r"(?:cd|pushd|popd|chdir|sl|set-location|push-location|pop-location|setcurrentdirectory",
        r"|eval|source|iex|invoke-expression|call)",
        r#"(?:$|[\s;&|)}`"'<>(\\,{])"#,
    ))
    .expect("a valid regex")
});

/// Constructs that build or fetch the script's text: the script read from standard input, and
/// Windows script files. ANSI-C and locale quotes (where escapes such as `\x63` turn into text)
/// are [`ansi::quote`]'s. An escape outside them (`printf '\143d'`) becomes a command only through `eval`, a
/// substitution in the command word or a pipe into another shell, which the other checks catch
/// or which can't move this one. Sourcing with `.` is caught as a command word.
static INDIRECTION: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)/dev/stdin|/dev/fd|/proc/self/fd|\.(?:ps1|bat|cmd)(?:$|[^a-z0-9_])")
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
    if INDIRECTION.is_match(text) || ansi::quote(text) {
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

mod ansi;
mod words;
use words::command_words;

#[cfg(test)]
mod tests;
