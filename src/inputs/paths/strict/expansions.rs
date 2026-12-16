//! Expansions the grammar lets stand. A value cigen doesn't see (a variable, a command's output,
//! a template, a glob) may name the script a command runs, by any route: a shell or interpreter
//! (`sh $S`), a wrapper (`xargs`, `find -exec`, `env`), a pipe into one (`cat $S | sh`), or text
//! another program runs (`bash -c 'sh $0' x`, `ruby -e "…"`). No list of runners can be finished,
//! so the rule is turned around: an expansion may stand only where it can't name a script that
//! runs. Those places are the workspace root before a literal path, an assignment's value, an
//! output redirection's target, the arguments of a few commands that run nothing (`echo`,
//! `printf`, `test` and `[`, `true`, `false`, `:`, `exit`, `return`, `rm`, `mkdir`, `touch`, `sleep`), and
//! the directory of a `cd`, `pushd` or `popd` (followed or left unplaced on its own). Anywhere else the command is
//! refused, and so is a command substitution holding an expansion, wherever it is, since it runs
//! its commands.

use super::lex::{Redirect, Word};
use crate::inputs::paths::ROOT;

/// Commands whose arguments may expand: they run no script, so a value cigen doesn't see can't
/// name one. `cd`, `pushd` and `popd` move, and a directory cigen can't place leaves the job
/// unhashable on its own.
const RUN_NOTHING: &[&str] = &[
    "echo", "printf", "test", "[", "[[", "true", "false", ":", "exit", "return", "cd", "pushd",
    "popd", // They change files, but run none: no option takes a program.
    "rm", "mkdir", "touch", // They print a name made from their arguments, and open nothing.
    "basename", "dirname", "tee", // `set` refuses any expansion itself (`checks::check_set`).
    "set", // It waits for the time its arguments give, and reads no file.
    "sleep",
];

/// Commands that read what a pipe hands them without running any of it, besides those that run
/// nothing. `sed` and `awk` aren't among them: each can run a command (`e`, `system()`).
const FILTERS: &[&str] = &[
    "cat", "grep", "egrep", "fgrep", "head", "tail", "sort", "uniq", "wc", "cut", "tr", "jq",
];

/// Whether the command `name` may come after a `|`: what it reads, it doesn't run.
pub(super) fn reads_without_running(name: &str) -> bool {
    runs_nothing(name) || FILTERS.contains(&name)
}

/// Whether the command `name` may hold an expansion among its arguments.
pub(super) fn runs_nothing(name: &str) -> bool {
    RUN_NOTHING.contains(&name)
}

/// Whether `word` holds a value cigen doesn't see outside quotes: an expansion other than the
/// workspace root, a glob, or a word a brace expansion made. A quoted `$` or glob character
/// counts only where another program may read it (`unseen`).
pub(super) fn unseen_unquoted(word: &Word, rooted: &dyn Fn(&str) -> String) -> bool {
    let expansion =
        (word.expansions.iter()).any(|range| !rooted(&word.text[range.start..]).starts_with(ROOT));
    expansion || word.glob || word.braced
}

/// Whether `word` holds a value cigen doesn't see: an expansion other than the workspace root, a
/// glob, a word a brace expansion made, or (from quotes) a `$` or backtick that text another
/// program reads may expand (`sh -c 'sh $0'`, `awk '{print $1}'`).
pub(super) fn unseen(word: &Word, rooted: &dyn Fn(&str) -> String) -> bool {
    let expansion =
        (word.expansions.iter()).any(|range| !rooted(&word.text[range.start..]).starts_with(ROOT));
    let glob = !word.expands && !word.literal && word.text.contains(['*', '?', '[']);
    let quoted = word.text.char_indices().any(|(at, c)| {
        matches!(c, '$' | '`') && !word.expansions.iter().any(|range| range.contains(&at))
    });
    expansion || glob || quoted || word.braced
}

/// Whether `word` holds a command substitution whose commands hold an expansion of their own
/// (`$(cat $F)`, `` `sh $S` ``), which runs wherever the word stands.
pub(super) fn substitutes_unseen(word: &Word, rooted: &dyn Fn(&str) -> String) -> bool {
    word.expansions.iter().any(|range| {
        let text = &word.text[range.clone()];
        let body = text
            .strip_prefix("$(")
            .and_then(|rest| rest.strip_suffix(')'))
            .or_else(|| {
                text.strip_prefix('`')
                    .and_then(|rest| rest.strip_suffix('`'))
            });
        body.is_some_and(|body| !rooted(text).starts_with(ROOT) && body.contains(['$', '`']))
    })
}

/// Whether the word at `index` of `args`, the arguments of `cp`, `mv` or `install`, is where it
/// writes, and its only expansions are expressions whose value is a plain token (`tmp/report-${{
/// job.check_run_id }}.json`): such a value can't climb out with `..` or name a script, and a
/// write's target may be any file (#431). A `-t` directory is left to the other rules.
pub(super) fn token_destination(name: &str, args: &[Word], index: usize) -> bool {
    if !matches!(name, "cp" | "mv" | "install") {
        return false;
    }
    let target_option = args.iter().any(|word| {
        word.text.starts_with("--t")
            || (word.text.strip_prefix('-'))
                .is_some_and(|letters| !letters.starts_with('-') && letters.contains('t'))
    });
    let paths = super::carried::targets::paths(name, args);
    let last = paths
        .last()
        .is_some_and(|(word, _)| std::ptr::eq(*word, &args[index]));
    !target_option && paths.len() >= 2 && last && token_only(&args[index])
}

/// Whether every expansion in `word` is an expression whose value is a plain token, and nothing
/// else in it is unseen.
pub(super) fn token_only(word: &Word) -> bool {
    let tokens = word.expansions.iter().all(|range| {
        (word.text[range.clone()].strip_prefix("${{"))
            .and_then(|rest| rest.strip_suffix("}}"))
            .is_some_and(|name| super::lex::token_expression(name.trim()))
    });
    let quoted = word.text.char_indices().any(|(at, c)| {
        matches!(c, '$' | '`') && !word.expansions.iter().any(|range| range.contains(&at))
    });
    !word.expansions.is_empty() && tokens && !quoted && !word.glob && !word.braced
}

/// Whether the word at `index` of `args`, the arguments of `name`, is a count as an option's
/// value: its expansions are numbers (the processor count and arithmetic on numbers, never a
/// typed `$#` or `$?`), and it's the value of an option that takes a count ([`COUNT_LONG`],
/// [`COUNT_SHORT`]), after it (`--jobs N`) or joined to it (`--jobs=N`, `-jN`). Anywhere else a
/// number may name a file: `python -u $((2+2))` runs `4`, `make -f $(nproc)` reads it, and a
/// shell or interpreter before it may take it as its script whatever the option.
pub(super) fn number_value(name: &str, args: &[Word], index: usize) -> bool {
    let word = &args[index];
    let numbers = (word.expansions.iter())
        .all(|range| &word.text[range.clone()] == super::lex::number::NUMBER);
    if !numbers || word.expansions.is_empty() {
        return false;
    }
    // A shell or interpreter before it may take it as its script (`perl -n $((4))`).
    let runs_scripts = std::iter::once(name)
        .chain(args[..index].iter().map(|word| word.text.as_str()))
        .any(|text| {
            // A versioned name runs the same interpreter (`python3.12`, `pypy3`, `ruby3.3`).
            let unversioned = text.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
            !text.contains('/')
                && (super::programs::is_shell(text)
                    || INTERPRETERS.contains(&text)
                    || INTERPRETERS.contains(&unversioned))
        });
    if runs_scripts {
        return false;
    }
    let mut rest = word.text.clone();
    for range in word.expansions.iter().rev() {
        rest.replace_range(range.clone(), "");
    }
    let digits = |text: &str| text.chars().all(|c| c.is_ascii_digit());
    // `-j` takes a count wherever it stands; `-n` and `-P` only for the programs that take one
    // there, since elsewhere they're flags (`sort -n 4`, `sudo -n 4`, `cat -n 4` read the file).
    let short: &[char] = PROGRAM_COUNTS
        .iter()
        .find(|(program, _)| *program == name)
        .map_or(COUNT_SHORT, |(_, letters)| *letters);
    let joined = match rest.split_once('=') {
        Some((option, value)) => COUNT_LONG.contains(&option) && digits(value),
        None => rest
            .strip_prefix('-')
            .and_then(|rest| rest.strip_prefix(short))
            .is_some_and(digits),
    };
    let after = index > 0 && {
        let option = args[index - 1].text.as_str();
        COUNT_LONG.contains(&option)
            || option
                .strip_prefix('-')
                .is_some_and(|letter| letter.len() == 1 && letter.starts_with(short))
    };
    joined || (digits(&rest) && after)
}

/// Long options whose value is a count of processes, threads or jobs.
const COUNT_LONG: &[&str] = &[
    "--jobs",
    "--parallel",
    "--workers",
    "--max-workers",
    "--concurrency",
    "--test-threads",
    "--threads",
    "--max-procs",
    "--numprocesses",
    "--processes",
    "--cpus",
];

/// The short option whose value is such a count for any program: `-j` (make, cargo, bundle,
/// ninja).
const COUNT_SHORT: &[char] = &['j'];

/// Programs that take a count after other short options too: `xargs -n`/`-P`, pytest-xdist's
/// `-n`, and the parallel_tests gem's `-n`.
const PROGRAM_COUNTS: &[(&str, &[char])] = &[
    ("xargs", &['j', 'n', 'P']),
    ("pytest", &['j', 'n']),
    ("py.test", &['j', 'n']),
    ("parallel_test", &['j', 'n']),
    ("parallel_rspec", &['j', 'n']),
    ("parallel_cucumber", &['j', 'n']),
];

/// Interpreters that take a script as an argument, past the shells.
const INTERPRETERS: &[&str] = &[
    "python", "pypy", "perl", "ruby", "node", "nodejs", "bun", "deno", "php", "lua", "luajit",
    "Rscript", "tclsh", "wish", "expect", "julia", "env", "exec", ".", "source",
];

/// Whether the command `name` with `args` only lists the project's file names a glob matches:
/// exactly `compgen -G '<glob>'`, the glob written out and quoted (no expansion, so it can't
/// split into `-C <command>`, and bash doesn't match it first, so no file name becomes an
/// option) and relative to the project, and no other option (`-C` and `-F` run a command
/// or function, `-W` expands words, bash 5.3's `-V` assigns a variable). Whether a file matches
/// decides what the step does next, so the step walk makes the glob an input
/// (`Carried::listed`): adding or removing a matching tracked file moves the hash.
pub(super) fn lists_files(name: &str, args: &[Word]) -> bool {
    let [option, glob] = args else {
        return false;
    };
    name == "compgen"
        && option.text == "-G"
        && glob.expansions.is_empty()
        && !glob.split
        && !glob.glob
        && !glob.braced
        && !glob.text.contains(['$', '`'])
        && project_glob(&glob.text)
}

/// Whether `glob` is a path relative to the project that stays inside it.
pub(super) fn project_glob(glob: &str) -> bool {
    !glob.is_empty()
        && !glob.starts_with(['/', '~', '-'])
        && !glob.contains('\\')
        && !glob.split('/').any(|part| part == "..")
}

/// Whether the command `name` (its word `command`) with `rest` and `redirects` holds a value
/// cigen doesn't see where it may name a script: anywhere, except an argument a program reads
/// as no script (`patterns::names_no_script`), a count (`number_value`), pytest's `-m` or `-k`
/// expression (`pytest_expr`), a token-named copy's
/// destination (`token_destination`), the arguments of a proven inline `filter`, and a command
/// that runs nothing or only lists files.
pub(super) fn names_unseen(
    name: &str,
    command: &Word,
    rest: &[Word],
    redirects: &[Redirect],
    filter: bool,
    rooted: &dyn Fn(&str) -> String,
) -> bool {
    let unseen = unseen(command, rooted)
        || (!filter
            && (rest.iter().enumerate()).any(|(index, word)| {
                unseen(word, rooted)
                    && !super::patterns::names_no_script(name, rest, index)
                    && !number_value(name, rest, index)
                    && !super::pytest_expr::expression(name, rest, index)
                    && !token_destination(name, rest, index)
            }))
        || redirects
            .iter()
            .any(|r| r.reads && unseen(&r.target, rooted));
    unseen && !runs_nothing(name) && !lists_files(name, rest)
}
