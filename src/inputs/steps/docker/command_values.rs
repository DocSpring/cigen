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
//! name stands as a word must be one that expands it.

use crate::inputs::steps::Walk;

/// What stands around a command input's name in a marked word. No word of a script holds it:
/// the shell reader's mark for an unreadable word is `\u{1}`.
pub(super) const MARK: char = '\u{2}';

impl Walk<'_> {
    /// `tokens` with each word made of the job's command inputs and literal text marked.
    pub(super) fn command_values_marked(&self, tokens: Vec<String>) -> Vec<String> {
        if self.rules.command_inputs.is_empty() {
            return tokens;
        }
        tokens
            .into_iter()
            .map(|token| self.marked(&token).unwrap_or(token))
            .collect()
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
    use super::only_expanded;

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
