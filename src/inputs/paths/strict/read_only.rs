//! Words a step's script names only for commands that read them and run nothing (#775):
//! `cp .env.test .env.development`, `grep A .env.test`. What such a file's text names isn't run,
//! so the search for a script that writes an environment file (`steps/env_files.rs`) doesn't
//! start there. Anything this doesn't read exactly leaves every word followed.

use super::lex::{Kind, Token, Word, tokens};
use std::collections::{BTreeMap, BTreeSet};

/// Commands that read the files they're given and run none of them, whatever their flags:
/// `grep -f` reads a pattern file. `sed`, `awk`, `find` and `xargs` may run what they read, and
/// `sort --compress-program` and `less` (through `LESSOPEN`) run a program, so they aren't here.
const READ_ONLY: &[&str] = &[
    "cat", "cmp", "cp", "diff", "egrep", "fgrep", "grep", "head", "tail", "wc",
];

/// Operators between commands this reads; any other (a subshell, a group, `!`) leaves every
/// word followed.
const SEPARATORS: &[&str] = &[";", "&&", "||", "&", "|"];

/// The words of `text` (as `paths::words` splits it) that every time they appear are an
/// argument of a command in [`READ_ONLY`], in a pipeline of such commands only. A comment, a
/// quote holding a script, a `$(…)` or any command not listed that names one leaves it out.
pub(in crate::inputs) fn only_read(text: &str) -> BTreeSet<String> {
    let Ok(tokens) = tokens(text, false) else {
        return BTreeSet::new();
    };
    let mut read: BTreeMap<&str, usize> = BTreeMap::new();
    for pipeline in pipelines(&tokens) {
        let Some(pipeline) = pipeline else {
            return BTreeSet::new();
        };
        let Some(commands) = pipeline
            .iter()
            .map(|command| read_only_arguments(command))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        for word in commands.into_iter().flatten() {
            for part in super::super::words(&word.text) {
                *read.entry(part).or_default() += 1;
            }
        }
    }
    let mut named: BTreeMap<&str, usize> = BTreeMap::new();
    for word in super::super::words(text) {
        *named.entry(word).or_default() += 1;
    }
    read.into_iter()
        .filter(|(word, count)| named.get(word) == Some(count))
        .map(|(word, _)| word.to_string())
        .collect()
}

/// The script's pipelines, each a list of commands; None for one this doesn't read.
fn pipelines(tokens: &[Token]) -> Vec<Option<Vec<Vec<&Token>>>> {
    let mut out = Vec::new();
    let mut pipeline: Vec<Vec<&Token>> = Vec::new();
    let mut command: Vec<&Token> = Vec::new();
    for token in tokens {
        match &token.kind {
            Kind::Op("|") => pipeline.push(std::mem::take(&mut command)),
            Kind::Op(op) if SEPARATORS.contains(op) => {
                pipeline.push(std::mem::take(&mut command));
                out.push(Some(std::mem::take(&mut pipeline)));
            }
            Kind::Newline => {
                pipeline.push(std::mem::take(&mut command));
                out.push(Some(std::mem::take(&mut pipeline)));
            }
            Kind::Op(_) => out.push(None),
            Kind::Word(_) | Kind::Redirect(_) => command.push(token),
        }
    }
    pipeline.push(command);
    out.push(Some(pipeline));
    out
}

/// The words a command reads, if it's a command in [`READ_ONLY`] whose words are all plain.
fn read_only_arguments<'t>(command: &[&'t Token]) -> Option<Vec<&'t Word>> {
    let mut words = Vec::new();
    for token in command {
        match &token.kind {
            Kind::Word(word) => {
                let plain = word.expansions.is_empty() && !word.glob && !word.braced;
                if !plain || word.assignment {
                    return None;
                }
                words.push(word);
            }
            // A file it writes (`> out`) holds what it read: running it later is refused where
            // it's run, as for any file a step writes by name.
            Kind::Redirect(redirect) if redirect.writes => {}
            Kind::Redirect(redirect) => words.push(&redirect.target),
            _ => return None,
        }
    }
    let (name, arguments) = words.split_first()?;
    if !name.literal || !READ_ONLY.contains(&name.text.as_str()) {
        return None;
    }
    if name.text == "cp" {
        return copied_from(arguments);
    }
    Some(arguments.to_vec())
}

/// `cp`'s sources: every word but the last, its destination. A copy that a later command runs
/// is refused there, as for any file a step writes by name. With a flag (`-t DIR` moves the
/// destination) the sources aren't told apart, so none counts.
fn copied_from<'t>(arguments: &[&'t Word]) -> Option<Vec<&'t Word>> {
    if arguments.iter().any(|word| word.text.starts_with('-')) {
        return None;
    }
    let (_, sources) = arguments.split_last()?;
    (!sources.is_empty()).then(|| sources.to_vec())
}

#[cfg(test)]
mod tests {
    use super::only_read;

    fn read(text: &str) -> Vec<String> {
        only_read(text).into_iter().collect()
    }

    #[test]
    fn a_file_only_read_is_listed() {
        assert_eq!(read("grep A .env.test"), [".env.test", "A"]);
        assert_eq!(read("cat .env.test | grep A"), [".env.test", "A"]);
        assert!(read("cp .env.test .env.development").contains(&".env.test".to_string()));
        assert!(read("cat .env.test > out.txt").contains(&".env.test".to_string()));
        assert!(read("grep -f .env.test tools/x.sh").contains(&".env.test".to_string()));
    }

    #[test]
    fn a_file_that_may_run_is_not() {
        for text in [
            "source .env.test",
            ". .env.test",
            "sh .env.test",
            "bash < .env.test",
            "cat .env.test | sh",
            "cat .env.test; sh .env.test",
            "cat .env.test # .env.test",
            "cp -t out .env.test",
            "sort .env.test",
            "eval \"$(cat .env.test)\"",
            "(cat .env.test)",
            "X=1 cat .env.test",
            "xargs -a .env.test sh",
            "sed e .env.test",
        ] {
            assert!(!only_read(text).contains(".env.test"), "{text}");
        }
    }
}
