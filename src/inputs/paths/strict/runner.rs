//! The script a runner runs: a shell (`sh $D`, `bash "${S}"`) or an interpreter (`python3 $F`)
//! given a script whose name comes from a variable, a command's output or a template
//! (`sh << parameters.script >>`, read as a variable) runs a file cigen can't name, so nothing
//! would place it among the job's inputs. Such a command is refused, wherever the runner stands
//! in it (`timeout 60 bash $S`, `nohup sh $S`). An expansion that is only the workspace root
//! before a literal path (`sh "$GITHUB_WORKSPACE/tools/x.sh"`) names the script as a literal does.

use super::lex::Word;
use crate::inputs::paths::ROOT;

/// Shells, whose first operand is the script they run (or, with `-c`, the text).
const SHELLS: &[&str] = &[
    "sh", "bash", "dash", "zsh", "ksh", "ksh93", "mksh", "ash", "yash", "posh", "fish",
];

/// Interpreters whose options and operands cigen doesn't know one by one: any expansion among
/// their arguments may name the code they run.
const INTERPRETERS: &[&str] = &[
    "ruby",
    "node",
    "nodejs",
    "perl",
    "php",
    "deno",
    "bun",
    "pwsh",
    "powershell",
    "rscript",
    "tclsh",
    "lua",
    "busybox",
];

/// Shell options that take the next word as their value.
const VALUE_OPTIONS: &[&str] = &["-o", "+o", "-O", "+O", "--rcfile", "--init-file"];

enum Runner {
    Shell,
    Interpreter,
}

fn runner(word: &Word) -> Option<Runner> {
    if !word.literal {
        return None;
    }
    let name = word.text.rsplit('/').next().unwrap_or_default();
    let name = name.to_ascii_lowercase();
    if SHELLS.contains(&name.as_str()) {
        Some(Runner::Shell)
    } else if INTERPRETERS.contains(&name.as_str()) || name.starts_with("python") {
        Some(Runner::Interpreter)
    } else {
        None
    }
}

/// Whether `word` may name a file other than the literal it reads as: an expansion that isn't
/// only the workspace root, or a glob.
fn unnamed(word: &Word, rooted: &dyn Fn(&str) -> String) -> bool {
    let expansion =
        (word.expansions.iter()).any(|range| !rooted(&word.text[range.start..]).starts_with(ROOT));
    let glob = !word.expands && !word.literal && word.text.contains(['*', '?', '[']);
    expansion || glob
}

/// Whether some runner among `words` (a command and its arguments) runs a script it names by
/// an expansion or a glob.
pub(super) fn runs_an_unnamed_script(words: &[Word], rooted: &dyn Fn(&str) -> String) -> bool {
    words.iter().enumerate().any(|(index, word)| {
        let rest = &words[index + 1..];
        match runner(word) {
            Some(Runner::Interpreter) => rest.iter().any(|word| unnamed(word, rooted)),
            Some(Runner::Shell) => shell_script_unnamed(rest, rooted),
            None => false,
        }
    })
}

/// A shell's arguments, up to and including its script (or its `-c` text): any of them unnamed.
/// Words after the script are only its arguments.
fn shell_script_unnamed(args: &[Word], rooted: &dyn Fn(&str) -> String) -> bool {
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if unnamed(word, rooted) {
            return true;
        }
        let text = word.text.as_str();
        if text == "--" {
            return words.next().is_some_and(|word| unnamed(word, rooted));
        }
        if VALUE_OPTIONS.contains(&text) {
            if words.next().is_some_and(|word| unnamed(word, rooted)) {
                return true;
            }
            continue;
        }
        if !text.starts_with(['-', '+']) {
            // The script, or the text `-c` runs; what follows is its arguments.
            return false;
        }
    }
    false
}
