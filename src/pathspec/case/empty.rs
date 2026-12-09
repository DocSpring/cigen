//! Which patterns match nothing, from the listing loading the config made: no git per pattern.

use super::CaseCheck;
use super::matching::Icase;

impl CaseCheck {
    /// For each of `patterns`, whether it matches no file (or submodule) as written in this
    /// listing. A pattern that isn't a valid glob, or is too big to match, counts as matching:
    /// loading reports those.
    pub fn matches_nothing<S: AsRef<str>>(&self, patterns: &[S]) -> Vec<bool> {
        let names: Vec<&str> = patterns.iter().map(AsRef::as_ref).collect();
        let (files, cache) = self.refusal_list();
        cache
            .matched(files, &self.links, &names, Icase::Unmatched)
            .iter()
            .map(|entry| entry.matched().is_some_and(|found| found.exact.is_empty()))
            .collect()
    }
}
