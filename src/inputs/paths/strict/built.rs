//! Paths built from a variable, and what a compound command's redirections read: a file the
//! grammar can't name.

use super::checks::check_words;
use super::expansions;
use super::lex::Word;
use super::{Kind, Parser, Refusal};
use crate::inputs::paths::ROOT;
use once_cell::sync::Lazy;
use regex::Regex;

/// Inside a command substitution, an expansion beside a `/`: its commands may open the path.
static BUILT_INSIDE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?s)^(?:\$\(|`).*(?:/[$`]|(?:\$[A-Za-z_]\w*|\$\{[^}]*\}|\$[0-9?#@*!$-]|\)|`)/)")
        .expect("a valid regex")
});

impl Parser<'_> {
    /// Redirections after a compound command, checked as a simple command's are.
    pub(super) fn redirections(&mut self) -> Result<(), Refusal> {
        let at = self.at();
        let mut redirects = Vec::new();
        while let Some(kind) = self.peek() {
            match kind {
                Kind::Redirect(redirect) => redirects.push(redirect.clone()),
                _ => break,
            }
            self.index += 1;
        }
        let targets: Vec<String> = redirects.iter().map(|r| r.target.text.clone()).collect();
        check_words(&[], &targets, at, &|text| self.rules.rooted(text))?;
        if redirects
            .iter()
            .any(|r| self.builds_a_path(&r.target, r.reads))
        {
            return Err(("a path built from a variable", at));
        }
        // What a compound command reads may be a script a command in it runs (`{ sh; } < $S`).
        let rooted = |text: &str| self.rules.rooted(text);
        let unseen = redirects.iter().any(|r| {
            expansions::substitutes_unseen(&r.target, &rooted)
                || r.reads && expansions::unseen(&r.target, &rooted)
        });
        if unseen {
            return Err(("a value cigen can't see where it may name a script", at));
        }
        // Any command in it may run a file the step wrote (`while read f; do sh "$f"; done < l`).
        if self.runs_written("{", &[], &redirects) {
            return Err((
                "a file the step wrote, run or read by a command that may run it",
                at,
            ));
        }
        self.record_written(None, &[], &redirects);
        self.record_substituted(redirects.iter().map(|r| &r.target), at)
    }

    /// Whether `word` reads a path built from a variable: when it `opens` a file, an expansion
    /// beside a `/` other than the workspace root (`$HOME/project` on CircleCI is only the
    /// root); anywhere, a command substitution holding one, which runs its commands.
    pub(super) fn builds_a_path(&self, word: &Word, opens: bool) -> bool {
        let beside_a_slash = word.expansions.iter().any(|range| {
            let (before, after) = (&word.text[..range.start], &word.text[range.end..]);
            (before.ends_with('/') || after.starts_with('/'))
                && !self
                    .rules
                    .rooted(&word.text[range.start..])
                    .starts_with(ROOT)
        });
        let in_a_substitution = (word.expansions.iter())
            .any(|range| BUILT_INSIDE.is_match(&self.rules.rooted(&word.text[range.clone()])));
        in_a_substitution || opens && beside_a_slash
    }
}
