//! A line that runs content the search can't see (#994). What runs exists only when the line
//! runs, so the search fails closed:
//!
//! - a pipe into a shell or another interpreter (`| sh`, `| python3`, `| "$SHELL"`,
//!   `| busybox sh`, a bare `| parallel`), or into `source` or `.` of `/dev/stdin`; an
//!   interpreter given its program as an option (`python3 -c`, `ruby -e`, `node -p`) reads
//!   stdin as data;
//! - `xargs` running one;
//! - a shell or an interpreter reading computed stdin: a here-string (`sh <<< "$(cat x)"`), a
//!   redirect from a substitution or a variable (`bash < <(cat x)`, `bash < "$f"`), or a
//!   here-document with an unquoted delimiter whose body expands something;
//! - `eval` of a string that isn't fully literal;
//! - a shell's, `source`'s or `.`'s script argument, or a command's first word, holding a
//!   substitution or a variable (`sh "$(find tools -name 'w*')"`, `sh "$f"`, `$TOOL`).
//!   `"$@"`, `$@`, `"$*"`, `$*` and `"$0"` run the caller's own words or the script itself,
//!   which the search reads already, and `$HOME/` is outside the project.
//!
//! A shell script (by its extension or `#!` line), a makefile, a justfile and a `package.json`
//! are read as shell. In a makefile, `$$` is the shell's `$` and every other `$` is make's own
//! expansion, read as text. Ruby, Python, JavaScript and Perl also hand strings to a shell, so
//! there a pipe, `xargs` and a shell's script argument count too; a backtick or an `eval` means
//! something else there. Other files (Rust, Markdown) don't run. Comment lines don't count. A
//! composite action's `run:` steps are read by the strict reader as the job's own steps.

use super::super::own_dirs::makefile;
use regex::{Captures, Regex};
use std::sync::LazyLock;

#[cfg(test)]
mod tests;

/// The shells a script argument hands text to.
const SHELLS: &str = "(?:sh|bash|zsh|dash|ksh)";

/// Every program that runs its stdin, or a file it's given, as code.
const INTERPRETERS: &str =
    r#"(?:sh|bash|zsh|dash|ksh|python[0-9.]*|ruby|node|perl|php|pwsh|"?\$\{?SHELL\}?"?)"#;

/// Wrappers that run the command after them, with their options.
const WRAPPERS: &str = r"(?:(?:sudo|env|command|exec|nohup|time)[ \t]+(?:-[^ \t]+[ \t]+)*)*";

/// Assignments before a command (`CI=1 cmd`), whose values hold no substitution or quote.
const PREFIXES: &str = r#"(?:[A-Za-z_][A-Za-z0-9_]*=[^ \t$`'"()]*[ \t]+)*"#;

/// Where a command starts: a line's start, after `;`, `&`, `|`, `(`, `!`, a `{ ` group or a
/// keyword that a command follows.
const STARTS: &str = concat!(
    r"(?:^|[;&|(!]|(?:^|[ \t;&|])\{[ \t]",
    r"|(?:^|[ \t])(?:then|do|else|if|elif|while|until|exec|time|command|sudo|nohup|xargs|env)[ \t])",
);

/// A pipe (not `||`) into a program: its name (`program`) and what follows it (`rest`).
static PIPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        concat!(
            r"(?:^|[^|])\|&?[ \t]*{WRAPPERS}{PREFIXES}(?:busybox[ \t]+)?",
            r#"(?P<program>"?\$\{{?SHELL\}}?"?|(?:[^ \t|;&'"]*/)?[A-Za-z0-9_.-]+)"#,
            r"(?P<rest>[^|;&)\n]*)",
        ),
        WRAPPERS = WRAPPERS,
        PREFIXES = PREFIXES,
    ))
    .expect("a valid regex")
});

/// `xargs` running an interpreter.
static XARGS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r#"(?:^|[^A-Za-z0-9_-])xargs(?:[ \t]+[^ \t|;&]+)*?[ \t]+(?:[^ \t|;&]*/)?{INTERPRETERS}(?:[ \t;&|)'"]|$)"#
    ))
    .expect("a valid regex")
});

/// An interpreter's here-string or redirect from computed text: `sh <<< "$(cat x)"`,
/// `bash < <(cat x)`, `bash < "$f"`.
static STDIN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        concat!(
            r"(?:^|[;&|({{ \t])(?:[^ \t|;&]*/)?{INTERPRETERS}(?:[ \t][^|;&\n]*)?",
            r#"(?:<<<[^|;&\n]*[$`]|[ \t]<[ \t]*(?:<\(|["']?\$|`))"#,
        ),
        INTERPRETERS = INTERPRETERS,
    ))
    .expect("a valid regex")
});

/// A here-document: whether its delimiter is quoted, and the delimiter.
static HEREDOC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?:^|[^<])<<(?P<dash>-?)[ \t]*(?P<quote>\\|['"]?)(?P<word>[A-Za-z_][A-Za-z0-9_]*)"#,
    )
    .expect("a valid regex")
});

/// An interpreter before a here-document on its line.
static HEREDOC_RUNS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?:^|[;&|({{ \t]|\$\()(?:[^ \t|;&]*/)?{INTERPRETERS}(?:[ \t]+[^ \t<|;&]+)*[ \t]*<<[^<]"
    ))
    .expect("a valid regex")
});

/// `eval` and its words, up to the command's end. In a makefile, make's own `$(eval` reads as
/// `@(eval` and doesn't match.
static EVAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^\(?|[;&|{ \t]|[^@]\()eval[ \t]+([^\n;&|]*)").expect("a valid regex")
});

/// A shell, `source` or `.` and its script argument (`word`), after its options.
static SCRIPT_ARG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r#"(?:^|[;&|({{ \t])(?:{SHELLS}|source|\.)[ \t]+(?:-[^ \t]*[ \t]+)*(?P<word>["']?[^ \t;&|]*)"#
    ))
    .expect("a valid regex")
});

/// A shell and its script argument, in another language's text (where ` . ` joins strings).
static SHELL_ARG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r#"(?:^|[;&|({{ \t'"`])(?:[^ \t|;&'"]*/)?{SHELLS}[ \t]+(?:-[^ \t]*[ \t]+)*(?P<word>["']?[^ \t;&|]*)"#
    ))
    .expect("a valid regex")
});

/// A command's first word (`word`), after assignments that prefix it.
static COMMAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r#"{STARTS}[ \t]*{PREFIXES}(?P<word>["']?[^ \t;&|=()"'`\\]*(?:\$\(|`)|["']?\$[^ \t;&|)]*)"#
    ))
    .expect("a valid regex")
});

/// Whether `line` ends a backslash-newline the shell removes: an odd run of trailing
/// backslashes (`a\\` ends with a literal one), on a line that holds no comment. In a comment
/// (`#` at the start or after a blank) the backslash is the comment's, and the next line is a
/// command of its own; a `#` anywhere else (in a quote, in `${#x}`) leaves the line alone too,
/// which reads each line by itself, as before.
fn continues(line: &str) -> bool {
    let trailing = line.len() - line.trim_end_matches('\\').len();
    trailing % 2 == 1 && !line.contains('#')
}

/// What a file's text is, for this search.
enum Language {
    /// Shell (a makefile's text already read as shell).
    Shell(String),
    /// Another language that hands strings to a shell.
    Code,
}

/// What `file` holds: shell (a script with a shell's extension or `#!` line, a makefile's
/// recipes, a justfile's or a `package.json`'s scripts), another language that runs shell, or
/// neither.
fn language(file: &str, text: &str) -> Option<Language> {
    let name = file.rsplit('/').next().unwrap_or(file);
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    let first = text.lines().next().unwrap_or_default();
    let shebang = |names: &[&str]| {
        first.starts_with("#!")
            && (first.split(['/', ' ', '\t'])).any(|word| {
                names
                    .iter()
                    .any(|name| word == *name || word.starts_with(&format!("{name}3")))
            })
    };
    if makefile(file) {
        // `$$` is the shell's `$`; any other `$` is make's.
        let shell = text
            .replace("$$", "\u{1}")
            .replace('$', "@")
            .replace('\u{1}', "$");
        return Some(Language::Shell(shell));
    }
    let shell = matches!(
        name,
        "justfile" | "Justfile" | ".justfile" | "package.json" | ".envrc"
    ) || matches!(
        extension,
        Some("sh" | "bash" | "zsh" | "ksh" | "dash" | "bats" | "just")
    ) || (extension.is_none() && shebang(&["sh", "bash", "zsh", "ksh", "dash"]));
    if shell {
        return Some(Language::Shell(text.to_string()));
    }
    let code = matches!(name, "Rakefile" | "rakefile" | "Gemfile")
        || matches!(
            extension,
            Some("rb" | "rake" | "py" | "js" | "mjs" | "cjs" | "ts" | "pl" | "pm")
        )
        || (extension.is_none() && shebang(&["ruby", "python", "node", "perl"]));
    code.then_some(Language::Code)
}

/// Whether a pipe's program (`found`) runs what it reads as code.
fn pipe_runs(found: &Captures) -> bool {
    let program = &found["program"];
    let rest = found["rest"].trim();
    let name = program.rsplit('/').next().unwrap_or(program);
    let options = || {
        rest.split_whitespace()
            .take_while(|word| word.starts_with('-'))
    };
    if program.contains("SHELL") || matches!(name, "sh" | "bash" | "zsh" | "dash" | "ksh") {
        return true;
    }
    if matches!(name, "source" | ".") {
        return rest.starts_with("/dev/stdin");
    }
    let interpreter = name.starts_with("python")
        && name["python".len()..]
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.')
        || matches!(name, "ruby" | "node" | "perl" | "php" | "pwsh");
    if interpreter {
        // A program given as an option (`-c`, `-e`, `-m`, `-p`, `-r`, `-Command`) reads stdin
        // as data.
        return !options().any(|option| option.contains(['c', 'e', 'm', 'p', 'r', 'C']));
    }
    // `parallel` with no command runs each line it reads.
    name == "parallel"
        && rest
            .split_whitespace()
            .all(|word| word.starts_with('-') || word.chars().all(|c| c.is_ascii_digit()))
}

/// The directories a word may start with that are outside the checkout: the home directory and
/// its caches, and the runner's own directories.
const OUTSIDE: [&str; 9] = [
    "$HOME/",
    "${HOME}/",
    "${XDG_CACHE_HOME:-$HOME/",
    "${XDG_DATA_HOME:-$HOME/",
    "${XDG_STATE_HOME:-$HOME/",
    "$RUNNER_TEMP/",
    "${RUNNER_TEMP}/",
    "$RUNNER_TOOL_CACHE/",
    "${RUNNER_TOOL_CACHE}/",
];

/// A shell assignment: its name and its value's first word.
static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^[ \t]*(?:(?:export|local|readonly|declare)[ \t]+)?([A-Za-z_][A-Za-z0-9_]*)=(\S*)"#,
    )
    .expect("a valid regex")
});

/// Whether `value` starts in a directory outside the checkout: [`OUTSIDE`], never `$HOME/work`
/// (the checkout on GitHub's hosted runners) or a path climbing out with `..`.
fn outside(value: &str) -> bool {
    let value = value.trim_matches(['"', '\'']);
    OUTSIDE.iter().any(|dir| {
        value.strip_prefix(dir).is_some_and(|rest| {
            let first = rest.split('/').next().unwrap_or_default();
            !first.eq_ignore_ascii_case("work") && !rest.contains("..")
        })
    })
}

/// The variables `text` assigns only values outside the checkout, as the start of a word
/// (`$dir/`, `${dir}/`).
fn outside_variables(text: &str) -> Vec<String> {
    let mut seen: std::collections::BTreeMap<&str, bool> = std::collections::BTreeMap::new();
    for line in text.lines() {
        if let Some(found) = ASSIGNMENT.captures(line) {
            let (name, value) = (found.get(1), found.get(2));
            let (Some(name), Some(value)) = (name, value) else {
                continue;
            };
            let all = seen.entry(name.as_str()).or_insert(true);
            *all &= outside(value.as_str());
        }
    }
    (seen.into_iter())
        .filter(|(_, all)| *all)
        .flat_map(|(name, _)| [format!("${name}/"), format!("${{{name}}}/")])
        .collect()
}

/// What a script argument or a command's first word holds.
#[derive(PartialEq)]
enum Word {
    /// Literal text, or the caller's words, the script itself, or a directory outside the
    /// checkout ([`OUTSIDE`], or a variable its file sets only to one).
    Plain,
    /// A variable (or, in another language, an interpolation: `#{x}`, `{x}`, `${x}`).
    Variable,
    /// A substitution: `$(...)`, `` `...` ``, `<(...)`.
    Substituted,
}

fn word(word: &str, code: bool, homes: &[String]) -> Word {
    let bare = word.trim_matches(['"', '\'']);
    if word.contains("$(") || word.contains('`') || word.contains("<(") {
        return Word::Substituted;
    }
    let variable = (word.contains('$') || (code && word.contains('{')))
        && !matches!(bare, "$@" | "$*" | "$0" | "${@}" | "${*}")
        && !outside(bare)
        && !homes.iter().any(|home| bare.starts_with(home.as_str()));
    if variable {
        Word::Variable
    } else {
        Word::Plain
    }
}

/// What a search looks for: content the search can't see run, or a variable as the command
/// or the script.
#[derive(Clone, Copy, PartialEq)]
enum Want {
    Content,
    Variable,
}

/// Whether any match of `pattern` in `line` passes `test`, matches overlapping: each search
/// starts a character past the last match's start, so `sh "sh $x"` finds both shells.
fn any_match(pattern: &Regex, line: &str, test: impl Fn(&Captures) -> bool) -> bool {
    let mut at = 0;
    while let Some(found) = pattern.captures_at(line, at) {
        if test(&found) {
            return true;
        }
        let start = found.get(0).map_or(line.len(), |whole| whole.start());
        match line[start..].chars().next() {
            Some(c) => at = start + c.len_utf8(),
            None => break,
        }
    }
    false
}

/// Whether a line of shell runs what `want` names, `homes` naming the variables its file sets
/// only outside the checkout.
fn shell_line(line: &str, homes: &[String], want: Want) -> bool {
    let words = |kind: Word| {
        any_match(&SCRIPT_ARG, line, |found| {
            word(&found["word"], false, homes) == kind
        }) || any_match(&COMMAND, line, |found| {
            word(&found["word"], false, homes) == kind
        })
    };
    match want {
        Want::Variable => words(Word::Variable),
        Want::Content => {
            (PIPE.captures_iter(line)).any(|found| pipe_runs(&found))
                || XARGS.is_match(line)
                || STDIN.is_match(line)
                || (EVAL.captures_iter(line)).any(|found| {
                    ["$", "`", "@(", "@{"]
                        .iter()
                        .any(|computed| found[1].contains(computed))
                })
                || words(Word::Substituted)
        }
    }
}

/// Whether shell `text` runs computed content. A here-document's body is data, unless an
/// interpreter reads it and its delimiter is unquoted, where an expansion in it counts. Lines
/// a backslash-newline continues are read as one (`pytest \` then `$(find tests)` passes the
/// substitution as an argument), as the shell reads them. In a single-quoted string the shell
/// leaves the backslash and newline in place, but joining moves nothing out of the quotes, and
/// a newline in quotes separates no commands. A makefile is joined after its `$$` reads as `$`;
/// make drops one leading tab from a continued recipe line, which reads the same as a blank in
/// the middle of a line.
fn shell_runs(text: &str, want: Want) -> bool {
    let homes = outside_variables(text);
    let mut body: Option<(String, bool, bool)> = None;
    let mut open = String::new();
    let mut joined;
    for physical in text.lines() {
        if body.is_none() {
            open.push_str(physical);
        }
        let line = match body {
            Some(_) => physical,
            None if continues(&open) => {
                open.pop();
                continue;
            }
            None => {
                joined = std::mem::take(&mut open);
                joined.as_str()
            }
        };
        if let Some((word, dash, runs)) = &body {
            let end = if *dash { line.trim_start() } else { line };
            if end == word {
                body = None;
            } else if want == Want::Content && *runs && (line.contains('$') || line.contains('`')) {
                return true;
            }
            continue;
        }
        if line.trim_start().starts_with('#') {
            continue;
        }
        if shell_line(line, &homes, want) {
            return true;
        }
        if let Some(found) = HEREDOC.captures(line) {
            let runs = found["quote"].is_empty() && HEREDOC_RUNS.is_match(line);
            body = Some((found["word"].to_string(), !found["dash"].is_empty(), runs));
        }
    }
    // A line still open at the end has nothing to join: it's read as it stands.
    !open.is_empty() && shell_line(&open, &homes, want)
}

/// Whether `text`, from `file`, runs content the search can't see: a pipe into an interpreter,
/// computed stdin, a non-literal `eval`, or a substitution as the command or the script. These
/// count wherever the file is reached.
pub(super) fn runs_computed(file: &str, text: &str) -> bool {
    search(file, text, Want::Content)
}

/// Whether `text`, from `file`, runs a variable as the command or the script (`$TOOL`,
/// `sh "$f"`): a script by a computed path, which a task runner's files don't count (#683), as
/// for `sh ${dir}x.sh`.
pub(super) fn runs_variable(file: &str, text: &str) -> bool {
    search(file, text, Want::Variable)
}

fn search(file: &str, text: &str, want: Want) -> bool {
    let shell = |c: char| matches!(c, '|' | '`' | '$' | '<' | '{');
    if !text.contains(shell) && !text.contains("eval") {
        return false;
    }
    match language(file, text) {
        None => false,
        Some(Language::Shell(shell)) => shell_runs(&shell, want),
        Some(Language::Code) => text.lines().any(|line| {
            let trimmed = line.trim_start();
            let shell_word = |kind: Word| {
                any_match(&SHELL_ARG, line, |found| {
                    word(&found["word"], true, &[]) == kind
                })
            };
            !trimmed.starts_with('#')
                && !trimmed.starts_with("//")
                && match want {
                    Want::Variable => shell_word(Word::Variable),
                    Want::Content => {
                        (PIPE.captures_iter(line)).any(|found| pipe_runs(&found))
                            || XARGS.is_match(line)
                            || shell_word(Word::Substituted)
                    }
                }
        }),
    }
}
