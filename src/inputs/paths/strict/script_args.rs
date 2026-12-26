//! The project scripts a step runs and the words it gives each (#664): `tools/check.sh tools`,
//! `sh tools/check.sh tools`. A folder among those words may hold what the script reads or
//! runs (`for f in "$1"/*.sh`), so the step walk hashes every file in it. Only plain words
//! count; text the lexer can't read gives nothing here, and the strict reader decides about it.

use super::lex::{Kind, Word};

/// The shells and interpreters whose first word that isn't an option is the script they run.
const RUNNERS: [&str; 10] = [
    "sh", "bash", "dash", "zsh", "ksh", "python", "python3", "node", "ruby", "perl",
];

/// The workspace, as a word names it: the project root.
const WORKSPACE: [&str; 2] = ["$GITHUB_WORKSPACE", "${GITHUB_WORKSPACE}"];

/// Each command of `text` that runs a script by a path: the script as written, and the plain
/// words after it that aren't options.
pub(in crate::inputs) fn script_arguments(text: &str) -> Vec<(String, Vec<String>)> {
    let Ok(tokens) = super::lex::tokens(text, false) else {
        return Vec::new();
    };
    let mut commands: Vec<Vec<&Word>> = vec![Vec::new()];
    for token in &tokens {
        match &token.kind {
            Kind::Word(word) => commands.last_mut().expect("one at least").push(word),
            Kind::Op(_) | Kind::Newline => commands.push(Vec::new()),
            Kind::Redirect(_) => {}
        }
    }
    commands
        .iter()
        .filter_map(|command| script(command))
        .collect()
}

/// The script `words` run and the plain words given to it.
fn script(words: &[&Word]) -> Option<(String, Vec<String>)> {
    let start = words.iter().position(|word| {
        !(word.assignment
            || (word.literal && matches!(word.text.as_str(), "sudo" | "env" | "exec")))
    })?;
    let (program, rest) = (words[start], &words[start + 1..]);
    if !program.literal {
        return None;
    }
    let plain = |words: &[&Word]| -> Vec<String> {
        (words.iter())
            .filter_map(|word| {
                // The workspace by name is the project root (`"$GITHUB_WORKSPACE"`).
                if WORKSPACE.contains(&word.text.as_str()) {
                    return Some(".".to_string());
                }
                if !word.literal {
                    return None;
                }
                match word.text.strip_prefix("--") {
                    // An option's value (`--dir=tools`); one in its own word (`--dir tools`) is
                    // a word of its own already (#939 review).
                    Some(option) => option.split_once('=').map(|(_, value)| value.to_string()),
                    None => (!word.text.starts_with('-')).then(|| word.text.clone()),
                }
            })
            .filter(|word| !word.is_empty())
            .collect()
    };
    let name = program.text.rsplit('/').next().unwrap_or_default();
    if RUNNERS.contains(&name) {
        let at = rest.iter().position(|word| !word.text.starts_with('-'))?;
        let script = rest[at];
        return script
            .literal
            .then(|| (script.text.clone(), plain(&rest[at + 1..])));
    }
    program
        .text
        .contains('/')
        .then(|| (program.text.clone(), plain(rest)))
}
