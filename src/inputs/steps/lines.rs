//! The line of a step that holds each directory word cigen couldn't place, for the warning.

use super::Walk;
use std::collections::BTreeSet;

impl Walk<'_> {
    /// Each directory word cigen couldn't place in `text` since `before`, with the line that
    /// holds it (`` `$DIR` in `cd "$DIR" && make` ``), so a warning names the step (#430).
    pub(super) fn name_lines(&mut self, before: &BTreeSet<String>, text: &str) {
        let added: Vec<String> = self.unplaced.difference(before).cloned().collect();
        for entry in added {
            let Some(word) = entry
                .strip_prefix('`')
                .and_then(|rest| rest.strip_suffix('`'))
            else {
                continue;
            };
            let Some(line) = text.lines().find(|line| holds_word(line, word)) else {
                continue;
            };
            let line: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
            let line = match line.char_indices().nth(60) {
                Some((at, _)) => format!("{}…", &line[..at]),
                None => line,
            };
            self.unplaced.remove(&entry);
            self.unplaced.insert(format!("{entry} in `{line}`"));
        }
    }
}

/// Whether `line` holds `word` whole: not as part of a longer name (`$D` in `$DIR`).
fn holds_word(line: &str, word: &str) -> bool {
    let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    line.match_indices(word).any(|(at, _)| {
        let after = line[at + word.len()..].chars().next();
        !(word.ends_with(name) && after.is_some_and(name))
            && !(word.starts_with(name) && line[..at].chars().next_back().is_some_and(name))
    })
}
