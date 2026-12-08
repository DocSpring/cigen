//! Expansions the grammar lets stand. A value cigen doesn't see (a variable, a command's output,
//! a template, a glob) may name the script a command runs, by any route: a shell or interpreter
//! (`sh $S`), a wrapper (`xargs`, `find -exec`, `env`), a pipe into one (`cat $S | sh`), or text
//! another program runs (`bash -c 'sh $0' x`, `ruby -e "…"`). No list of runners can be finished,
//! so the rule is turned around: an expansion may stand only where it can't name a script that
//! runs. Those places are the workspace root before a literal path, an assignment's value, an
//! output redirection's target, the arguments of a few commands that run nothing (`echo`,
//! `printf`, `test` and `[`, `true`, `false`, `:`, `exit`, `return`, `rm`, `mkdir`, `touch`), and
//! the directory of a `cd`, `pushd` or `popd` (followed or left unplaced on its own). Anywhere else the command is
//! refused, and so is a command substitution holding an expansion, wherever it is, since it runs
//! its commands.

use super::lex::Word;
use crate::inputs::paths::ROOT;

/// Commands whose arguments may expand: they run no script, so a value cigen doesn't see can't
/// name one. `cd`, `pushd` and `popd` move, and a directory cigen can't place leaves the job
/// unhashable on its own.
const RUN_NOTHING: &[&str] = &[
    "echo", "printf", "test", "[", "[[", "true", "false", ":", "exit", "return", "cd", "pushd",
    "popd", // They change files, but run none: no option takes a program.
    "rm", "mkdir", "touch",
    "tee", // `set` refuses any expansion itself (`checks::check_set`).
    "set",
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
