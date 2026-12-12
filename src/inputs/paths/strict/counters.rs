//! Loop counters in arithmetic: `for attempt in 1 2 3; do …; sleep $((attempt * 15)); done`.
//! Bash evaluates a variable's value in arithmetic as an expression, and an array subscript
//! there runs its command substitutions (`x='a[$(sh run.sh)]'; $((x))`), so arithmetic on a
//! variable is a number only where cigen knows the value is one. Inside the body of a `for` over
//! literal numbers, the loop sets the variable to one of them before each pass, and nothing in
//! the body may set it again: no word there names it bare (`attempt=`, `read attempt`, `let
//! attempt++`, `unset attempt`), it calls no function the step defined, which runs in the same shell, and
//! the step declares no name reference (`declare -n`). The grammar refuses the other ways to run text there (`source`, `.`, `eval`).
//! Anywhere else, such arithmetic is refused as before.

use super::lex::{Kind, Word};
use super::{Parser, Refusal, Why};

impl Parser<'_> {
    /// After reading the body of `for name in words`, from token `from` to `to` (its `done`):
    /// records it as where `name` counts when the loop counts over literal numbers and nothing in
    /// the body may set `name` again.
    pub(super) fn record_counter(&mut self, name: &str, words: &[Word], from: usize, to: usize) {
        let numbers = !words.is_empty()
            && words.iter().all(|word| {
                word.literal
                    && !word.text.is_empty()
                    && word.text.bytes().all(|b| b.is_ascii_digit())
            });
        let body = self.tokens.get(from..to).unwrap_or_default();
        let untouched = body.iter().all(|token| match &token.kind {
            Kind::Word(word) => {
                !bare(&word.text, name)
                    && !self
                        .functions
                        .iter()
                        .any(|(function, ..)| *function == word.text)
            }
            _ => true,
        });
        if numbers && untouched && !self.names_references() {
            let at = |index: usize| self.tokens.get(index).map_or(usize::MAX, |token| token.at);
            self.counters.push((name.to_string(), at(from), at(to)));
        }
    }

    /// Whether the step declares a name reference (`declare -n r=attempt`), which sets the
    /// variable it names under another name. They don't outlast the step's shell.
    fn names_references(&self) -> bool {
        let words: Vec<&str> = (self.tokens.iter())
            .map(|token| match &token.kind {
                Kind::Word(word) => word.text.as_str(),
                _ => "",
            })
            .collect();
        words.iter().enumerate().any(|(index, word)| {
            matches!(*word, "declare" | "typeset" | "local")
                && (words[index + 1..].iter())
                    .take_while(|option| option.starts_with('-'))
                    .any(|option| option.contains('n'))
        })
    }

    /// The first arithmetic on a variable (`counted`, with where) outside the body of a loop
    /// counting over literal numbers with that name.
    pub(super) fn uncounted(&self, counted: &[(String, usize)]) -> Option<Refusal> {
        counted.iter().find_map(|(name, at)| {
            let inside = (self.counters.iter())
                .any(|(counter, from, to)| counter == name && (*from..*to).contains(at));
            (!inside).then_some((Why::Arithmetic, *at))
        })
    }
}

/// Whether `text` names the variable `name` other than to read it (`$name`, `${name}`): an
/// assignment, an argument that sets it, an option cluster ending in it (`read -ai`), or plain
/// text holding it.
fn bare(text: &str, name: &str) -> bool {
    // An option cluster ending in it sets it (`read -ai`, `printf -vi x`).
    if text.starts_with('-') && text.len() > name.len() && text.ends_with(name) {
        return true;
    }
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(name).any(|(at, _)| {
        let before = &text[..at];
        let after = &text[at + name.len()..];
        let whole = !before.ends_with(ident) && !after.starts_with(ident);
        let read = before.ends_with('$') || (before.ends_with("${") && after.starts_with('}'));
        whole && !read
    })
}

#[cfg(test)]
mod tests {
    use super::bare;

    #[test]
    fn only_a_read_of_the_name_is_not_bare() {
        for (text, is_bare) in [
            ("$attempt", false),
            ("${attempt}", false),
            ("log-$attempt.txt", false),
            ("attempts", false),
            ("my_attempt", false),
            ("attempt", true),
            ("attempt=3", true),
            ("ref=attempt", true),
            ("${attempt:-x}", true),
            ("${!attempt}", true),
            ("attempt++", true),
            ("-aattempt", true),
            ("-raattempt", true),
            ("-vattempt", true),
            ("--attempt", true),
            ("-attempts", false),
        ] {
            assert_eq!(bare(text, "attempt"), is_bare, "{text}");
        }
    }
}
