//! An image reference made of the job's named command inputs (#806): `"ci:base-${BASE_TAG}"`,
//! where `inputs: [{command: ..., name: BASE_TAG}]` gives the steps `$BASE_TAG`. The hash covers
//! the command's output, and fills the reference in with it when it looks the image up
//! (`images::pin`), so such a reference is one cigen sees.
//!
//! Each such variable is marked in the script's words ([`MARK`]) before the image readers see
//! them, so a tag, a run and the unseen-pull check (`later_use.rs`) all count it as seen. A run's
//! reference goes to the pin as `${NAME}`.
//!
//! A variable counts only while nothing gives it another value: the job's environment
//! (modules included), an earlier step's write to an environment file, or the step itself (its
//! `env:`, an assignment, `read`, `export`), found by the step's raw text: each place the
//! name stands as a word must be one that expands it. A step that may set variables in ways its
//! text doesn't show ([`may_set_variables`]: `.`, `source`, `eval`, a function, `set -a`, a
//! builtin given a computed name, a word cigen can't read) leaves every one unseen.

use crate::inputs::steps::Walk;

/// What stands around a command input's name in a marked word. No word of a script holds it:
/// the shell reader's mark for an unreadable word is `\u{1}`.
pub(super) const MARK: char = '\u{2}';

impl Walk<'_> {
    /// `tokens` with each word made of the job's command inputs and literal text marked.
    pub(super) fn command_values_marked(&self, tokens: Vec<String>) -> Vec<String> {
        if !self.command_values_hold(&tokens) {
            return tokens;
        }
        tokens
            .into_iter()
            .map(|token| self.marked(&token).unwrap_or(token))
            .collect()
    }

    /// Whether a script of `tokens` (its `$( )` and `sh -c` text included) may hold command
    /// inputs' values at all.
    pub(super) fn command_values_hold(&self, tokens: &[String]) -> bool {
        !self.rules.command_inputs.is_empty() && !may_set_variables(tokens, &self.step_text)
    }

    /// `word` with each `$NAME` and `${NAME}` marked, when every expansion in it is one of the
    /// job's command inputs nothing else sets.
    pub(super) fn marked(&self, word: &str) -> Option<String> {
        if !word.contains('$') {
            return None;
        }
        let mut marked = String::new();
        let mut rest = word;
        while let Some(start) = rest.find('$') {
            marked.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let (name, len) = match after.strip_prefix('{') {
                Some(braced) => {
                    let end = braced.find('}')?;
                    (&braced[..end], end + 2)
                }
                None => {
                    let end = (after.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')))
                        .unwrap_or(after.len());
                    (&after[..end], end)
                }
            };
            if !self.command_value(name) {
                return None;
            }
            marked.push(MARK);
            marked.push_str(name);
            marked.push(MARK);
            rest = &after[len..];
        }
        marked.push_str(rest);
        Some(marked)
    }

    /// Whether `$name` holds what the job's command input `name` printed when the step runs.
    fn command_value(&self, name: &str) -> bool {
        let valid = name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        valid
            && self.rules.command_inputs.contains(name)
            && !self.resolved_env.iter().any(|(set, _)| set == name)
            && !self.left_env_file()
            && !self.env_file_mentioned
            && only_expanded(&self.step_text, name)
    }
}

/// Builtins that run text or a file in this shell, or replace it: what they set can't be seen.
const RUNS_HERE: &[&str] = &[".", "source", "eval", "exec", "builtin", "enable", "trap"];

/// Builtins that set the variables their arguments name: a computed name may be any.
const SETS_NAMED: &[&str] = &[
    "export",
    "declare",
    "typeset",
    "local",
    "readonly",
    "read",
    "mapfile",
    "readarray",
    "getopts",
    "printf",
    "unset",
    "let",
];

/// Whether a script of `tokens`, in a step whose raw text is `step_text`, may set a variable
/// without its text naming it: a builtin that runs text or a file here ([`RUNS_HERE`], `command`
/// other than `-v`), one of [`SETS_NAMED`] given a computed name, `set -a` (allexport), a
/// function (defined by `()` or `function` in the raw text), or a word cigen can't read.
pub(super) fn may_set_variables(tokens: &[String], step_text: &str) -> bool {
    use crate::inputs::paths::UNREADABLE;
    if tokens.iter().any(|token| token.contains(UNREADABLE)) || defines_function(step_text) {
        return true;
    }
    super::runs::commands(tokens).iter().any(|(_, words, _)| {
        let Some((first, rest)) = words.split_first() else {
            return false;
        };
        let computed = rest.iter().any(|word| word.contains(['$', '`']));
        RUNS_HERE.contains(first)
            || (*first == "command" && !matches!(rest.first(), Some(&"-v" | &"-V")))
            || (SETS_NAMED.contains(first) && computed)
            || (*first == "set" && rest.iter().any(|word| allexport(word)))
    })
}

/// Whether `word`, an argument of `set`, turns on allexport (`-a`, `-ea`, `-o allexport`).
fn allexport(word: &str) -> bool {
    word == "allexport"
        || (word.starts_with(['-', '+']) && !word.starts_with("--") && word[1..].contains('a'))
}

/// Whether `text` may define a shell function: `name()` or the word `function`.
fn defines_function(text: &str) -> bool {
    let bytes = text.as_bytes();
    let parens = (0..bytes.len()).any(|at| {
        bytes[at] == b'('
            && text[at + 1..]
                .trim_start_matches([' ', '\t'])
                .starts_with(')')
            && !text[..at].ends_with('$')
    });
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let function = text.match_indices("function").any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + 8..].chars().next();
        !before.is_some_and(word) && !after.is_some_and(word)
    });
    parens || function
}

/// Whether every place `name` stands as a word in `text` expands it (`$name`, `${name}`).
fn only_expanded(text: &str, name: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut from = 0;
    while let Some(found) = text[from..].find(name) {
        let at = from + found;
        let end = at + name.len();
        from = end;
        let before = text[..at].chars().next_back();
        let after = text[end..].chars().next();
        if before.is_some_and(word) || after.is_some_and(word) {
            continue;
        }
        let expanded =
            text[..at].ends_with('$') || (text[..at].ends_with("${") && after == Some('}'));
        if !expanded {
            return false;
        }
    }
    true
}

/// `reference` with each marked name written `${NAME}`, as the pin fills it in.
pub(super) fn unmarked(reference: &str) -> String {
    let mut out = String::new();
    for (index, part) in reference.split(MARK).enumerate() {
        if index % 2 == 1 {
            out.push_str("${");
            out.push_str(part);
            out.push('}');
        } else {
            out.push_str(part);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{may_set_variables, only_expanded};

    #[test]
    fn a_step_that_may_set_variables_unseen_leaves_none_seen() {
        let reads = |text: &str| {
            let tokens = crate::inputs::paths::shell_tokens(text, false);
            may_set_variables(&tokens, text)
        };
        for text in [
            ". ./ci/env.sh; docker run \"ci:$T\"",
            "source ci/env.sh && docker run \"ci:$T\"",
            "eval \"$SETUP\"; docker run \"ci:$T\"",
            "set -ea; docker run \"ci:$T\"",
            "set -o allexport; docker run \"ci:$T\"",
            "export \"$V\"; docker run \"ci:$T\"",
            "setup() { :; }; setup; docker run \"ci:$T\"",
            "function setup { :; }; docker run \"ci:$T\"",
            "command . ci/env.sh; docker run \"ci:$T\"",
        ] {
            assert!(reads(text), "{text}");
        }
        for text in [
            "set -euo pipefail; docker run \"ci:$T\"",
            "export CI=1; command -v docker; docker run \"ci:$T\"",
            "echo \"$(date)\"; docker run \"ci:$T\"",
        ] {
            assert!(!reads(text), "{text}");
        }
    }

    #[test]
    fn a_name_set_anywhere_in_the_step_is_one_the_step_may_change() {
        assert!(only_expanded(r#"docker run "ci:${T}" x; echo $T"#, "T"));
        assert!(only_expanded("echo $TAGS $T_X", "T"));
        for text in [
            "T=1; docker run ci:$T",
            "export T; docker run ci:$T",
            "read T",
            r#"{"env":{"T":"x"}}"#,
        ] {
            assert!(!only_expanded(text, "T"), "{text}");
        }
    }
}
