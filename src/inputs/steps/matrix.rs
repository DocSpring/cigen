//! A job's GitHub matrix values: GitHub puts `${{ matrix.<key> }}` in before the shell runs, so
//! where cigen knows every value a key takes (each a plain word, which adds no shell syntax), a
//! step's text is read once with each, and the files named by any of them count.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

/// A matrix value that's safe to paste into a script (letters, digits and `._-+/:@`), as GitHub
/// writes it.
pub(super) fn plain(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        _ => return None,
    };
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-+/:@".contains(c));
    plain.then_some(text)
}

/// The values each key of `strategy.matrix` in the job's `github:` block may take, for the keys
/// whose every value is a plain word or empty: its list, and the value of each `include` entry
/// that sets it. Where a combination may not set a key (a key only `include` entries set, or an
/// entry that may make a combination of its own without a listed key), it's empty there too, as
/// GitHub puts it in (#606): a superset of the values, each read. No key is in the result when
/// the matrix is an expression or holds a shape cigen doesn't read.
pub(crate) fn values(github: Option<&Mapping>) -> BTreeMap<String, BTreeSet<String>> {
    let Some(matrix) = github
        .and_then(|block| block.get("strategy"))
        .and_then(|strategy| strategy.get("matrix"))
    else {
        return BTreeMap::new();
    };
    let Some(matrix) = matrix.as_mapping() else {
        return BTreeMap::new();
    };
    // Each key's values, or None once one isn't plain.
    let mut keys: BTreeMap<String, Option<BTreeSet<String>>> = BTreeMap::new();
    for (key, values) in matrix {
        match (key.as_str(), values) {
            (None, _) => return BTreeMap::new(),
            (Some("exclude" | "include"), _) => {}
            (Some(key), Value::Sequence(values)) => {
                let values: Option<BTreeSet<String>> = values.iter().map(word).collect();
                keys.insert(key.to_string(), values);
            }
            (Some(key), _) => {
                keys.insert(key.to_string(), None);
            }
        }
    }
    let listed: BTreeSet<String> = keys.keys().cloned().collect();
    // The keys each include entry sets.
    let mut entries: Vec<BTreeSet<String>> = Vec::new();
    match matrix.get("include") {
        None => {}
        Some(Value::Sequence(list)) => {
            for entry in list {
                let Some(entry) = entry.as_mapping() else {
                    return BTreeMap::new();
                };
                let mut set = BTreeSet::new();
                for (key, value) in entry {
                    let Some(key) = key.as_str() else {
                        return BTreeMap::new();
                    };
                    set.insert(key.to_string());
                    let own = keys
                        .entry(key.to_string())
                        .or_insert_with(|| Some(BTreeSet::new()));
                    match (own.as_mut(), word(value)) {
                        (Some(values), Some(value)) => {
                            values.insert(value);
                        }
                        _ => *own = None,
                    }
                }
                entries.push(set);
            }
        }
        Some(_) => return BTreeMap::new(),
    }
    keys.into_iter()
        .filter_map(|(key, values)| {
            let mut values = values?;
            // An entry that sets a listed key may not match a combination, and makes one of its
            // own with only the keys it sets. One that sets no listed key extends every
            // combination, so a key only entries set is unset only where no entry sets it.
            let unset = if listed.contains(&key) {
                (entries.iter()).any(|set| !set.contains(&key) && !set.is_disjoint(&listed))
            } else {
                !listed.is_empty() || entries.iter().any(|set| !set.contains(&key))
            };
            if unset {
                values.insert(String::new());
            }
            Some((key, values))
        })
        .collect()
}

/// A matrix value as [`plain`] reads it, or empty: GitHub puts an empty value in as nothing.
fn word(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if text.is_empty() => Some(String::new()),
        _ => plain(value),
    }
}

/// The most combinations of matrix values a step's text is read with.
const MOST_COMBINATIONS: usize = 64;

static MATRIX: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\$\{\{\s*matrix\.(?P<key>[A-Za-z0-9_-]+)\s*\}\}").expect("a valid regex")
});

/// `text` with each `${{ matrix.<key> }}` it holds replaced, once for every combination of the
/// values `values` gives those keys. None when it holds none, names a key whose values aren't
/// known, or would be read more than [`MOST_COMBINATIONS`] times: the expression stays, and the
/// grammar refuses it.
pub(super) fn instances(
    text: &str,
    values: &BTreeMap<String, BTreeSet<String>>,
) -> Option<Vec<String>> {
    substituted(text, &MATRIX, values)
}

/// `text` with each match of `pattern` replaced by a value of the key its `key` group names,
/// once for every combination of the values `values` gives the keys it holds, keeping the
/// match's `pre` group (a character before it) if it has one. None when it holds no match,
/// names a key with no values, or would be read more than [`MOST_COMBINATIONS`] times.
pub(super) fn substituted(
    text: &str,
    pattern: &Regex,
    values: &BTreeMap<String, BTreeSet<String>>,
) -> Option<Vec<String>> {
    let named: BTreeSet<&str> = pattern
        .captures_iter(text)
        .map(|captures| captures.name("key").map_or("", |key| key.as_str()))
        .collect();
    if named.is_empty() {
        return None;
    }
    let mut combinations = vec![BTreeMap::new()];
    for key in named {
        let options = values.get(key)?;
        combinations = combinations
            .into_iter()
            .flat_map(|chosen: BTreeMap<&str, &String>| {
                options.iter().map(move |value| {
                    let mut chosen = chosen.clone();
                    chosen.insert(key, value);
                    chosen
                })
            })
            .collect();
        if combinations.len() > MOST_COMBINATIONS {
            return None;
        }
    }
    let texts = combinations.iter().map(|chosen| {
        pattern
            .replace_all(text, |captures: &regex::Captures| {
                let pre = captures.name("pre").map_or("", |pre| pre.as_str());
                let key = captures.name("key").map_or("", |key| key.as_str());
                format!("{pre}{}", chosen[key])
            })
            .into_owned()
    });
    Some(texts.collect())
}

impl super::Walk<'_> {
    /// `text` read once with each matrix value GitHub puts in, in one pass: a value put in is
    /// not read again. `filled` says the command's parameters are already in.
    pub(super) fn text_with_matrix(
        &mut self,
        text: &str,
        starts: &super::Starts,
        script: bool,
        filled: bool,
    ) {
        if let Some(texts) = instances(text, &self.matrix) {
            // One budget for both: each matrix instance gets its share.
            let most = super::conditional::MOST_TEXTS / texts.len().max(1);
            for text in &texts {
                self.with_choices(text, starts, script, filled, most);
            }
            return;
        }
        self.with_choices(text, starts, script, filled, super::conditional::MOST_TEXTS);
    }

    /// `text` read once with each value its conditional expressions can give
    /// (`cond && 'a' || 'b'`, [`super::conditional`]), at most `most` times, or as it stands.
    /// Only GitHub puts an expression's value in before the shell runs: on CircleCI the text is
    /// the shell's as it stands.
    fn with_choices(
        &mut self,
        text: &str,
        starts: &super::Starts,
        script: bool,
        filled: bool,
        most: usize,
    ) {
        let choices = if self.rules.circleci() {
            None
        } else {
            super::conditional::instances(text, most)
        };
        match choices {
            Some(texts) => {
                for text in texts {
                    self.read(&text, starts, script, filled);
                }
            }
            None => self.read(text, starts, script, filled),
        }
    }
}

#[cfg(test)]
#[path = "matrix_tests.rs"]
mod tests;
