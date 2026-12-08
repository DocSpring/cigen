//! Where a literal file under the action path may stand: what runs it decides the language it's
//! read in, not its name. A file is accepted only as the command itself, when its first line
//! names `sh` or `bash` or it has no `#!` line, or as what `sh`, `bash`, `source` or `.` runs.
//! Anywhere else (after `python3`, `node`, `ruby`, `cat`) cigen can't tell how it's read, so the
//! action is unhashable.

use super::SHELL_SHEBANG;
use std::path::Path;

/// Words that may come before a command without changing what runs it.
const PREFIXES: &[&str] = &[
    "!", "then", "do", "else", "if", "elif", "while", "until", "exec",
];

/// Whether the literal file `path` under the action directory `dir`, mentioned at `start` of
/// `text` (its opening quote, if any, already behind `start`), is run as a shell script.
pub(super) fn run_as_shell(text: &str, start: usize, path: &str, dir: &Path) -> bool {
    let before = text[..start].trim_end_matches(['"', '\'']);
    let command_start = before
        .rfind(|c: char| "\n;|&(`{".contains(c))
        .map_or(0, |at| at + 1);
    let mut words = before[command_start..]
        .split_whitespace()
        .skip_while(|word| PREFIXES.contains(word) || is_assignment(word));
    let Some(runner) = words.next() else {
        // The command itself: the kernel reads its first line, and a file with no `#!` line is
        // run by the shell that runs the command (`sh` and `bash` both, when the kernel won't).
        return shell_script(dir, Path::new(path));
    };
    let shell = runner
        .rsplit('/')
        .next()
        .is_some_and(|name| matches!(name, "sh" | "bash"));
    let sourced = matches!(runner, "source" | ".");
    // A shell's own options that don't take a word (never `-c`, which runs its word as text).
    let options_only = words.all(|word| {
        shell
            && word.len() > 1
            && word.starts_with('-')
            && word[1..].chars().all(|c| "euxv".contains(c))
    });
    (shell || sourced) && options_only
}

/// Whether the file at `path` (relative to `dir`), run as a command, is read by a shell: the kernel reads its first
/// line, and a file with no `#!` line is run by the shell that runs the command (`sh` and `bash`
/// both, when the kernel won't).
pub(super) fn shell_script(dir: &Path, path: &Path) -> bool {
    crate::tree::read_to_string(dir, path)
        .ok()
        .flatten()
        .is_some_and(|script| SHELL_SHEBANG.is_match(&script) || !script.starts_with("#!"))
}

/// `NAME=value`, which sets a variable for the command after it.
fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !name.starts_with(|c: char| c.is_ascii_digit())
    })
}
