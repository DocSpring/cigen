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
/// whose every value is a plain word: its list, and the value of each `include` entry that sets
/// it. A key only an `include` entry sets isn't in the result (which combination it joins
/// decides whether it's set at all), nor is any key when the matrix is an expression or holds a
/// shape cigen doesn't read.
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
                let values: Option<BTreeSet<String>> = values.iter().map(plain).collect();
                keys.insert(key.to_string(), values);
            }
            (Some(key), _) => {
                keys.insert(key.to_string(), None);
            }
        }
    }
    match matrix.get("include") {
        None => {}
        Some(Value::Sequence(entries)) => {
            for entry in entries {
                let Some(entry) = entry.as_mapping() else {
                    return BTreeMap::new();
                };
                for (key, value) in entry {
                    let Some(own) = key.as_str().and_then(|key| keys.get_mut(key)) else {
                        continue;
                    };
                    match (own.as_mut(), plain(value)) {
                        (Some(values), Some(value)) => {
                            values.insert(value);
                        }
                        _ => *own = None,
                    }
                }
            }
        }
        Some(_) => return BTreeMap::new(),
    }
    keys.into_iter()
        .filter_map(|(key, values)| Some((key, values?)))
        .collect()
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
mod tests {
    use super::{instances, values};
    use std::collections::{BTreeMap, BTreeSet};

    fn of(yaml: &str) -> BTreeMap<String, BTreeSet<String>> {
        let block: serde_yaml::Mapping = serde_yaml::from_str(yaml).unwrap();
        values(Some(&block))
    }

    fn keys(yaml: &str) -> Vec<String> {
        of(yaml).into_keys().collect()
    }

    #[test]
    fn only_keys_whose_every_value_is_a_known_plain_word_have_values() {
        assert_eq!(
            keys("strategy: {matrix: {target: [x86_64, aarch64], n: [1, 2], flag: [true]}}"),
            ["flag", "n", "target"]
        );
        assert!(keys("strategy: {matrix: {target: [x86_64, 'a; cd ..']}}").is_empty());
        // A quote would close the quotes around `pytest -m "${{ matrix.markers }}"` (#870).
        assert!(keys("strategy: {matrix: {markers: [slow, 'x\" -p y']}}").is_empty());
        assert_eq!(
            keys("strategy: {matrix: {target: [x], other: ['$(x)']}}"),
            ["target"]
        );
        assert!(
            keys("strategy: {matrix: {target: [x], include: [{target: 'y z'}]}}").is_empty(),
            "an include entry's value counts"
        );
        // A key only an include entry sets may or may not be set: its value isn't known.
        assert_eq!(
            keys("strategy: {matrix: {target: [x], include: [{extra: y}]}}"),
            ["target"]
        );
        assert!(keys("strategy: {matrix: '${{ fromJSON(inputs.m) }}'}").is_empty());
        assert!(keys("strategy: {matrix: {target: '${{ fromJSON(inputs.t) }}'}}").is_empty());
        assert!(keys("strategy: {matrix: {target: [x], include: '${{ x }}'}}").is_empty());
        assert!(keys("strategy: {matrix: {target: [['nested']]}}").is_empty());
    }

    #[test]
    fn an_include_entry_adds_its_value_to_a_listed_key() {
        let values = of("strategy: {matrix: {os: [linux], include: [{os: windows}]}}");
        assert_eq!(
            values["os"],
            BTreeSet::from(["linux".into(), "windows".into()])
        );
    }

    #[test]
    fn a_text_is_read_once_per_combination_of_the_keys_it_names() {
        let values = of("strategy: {matrix: {a: [x, y], b: [1, 2], c: [z]}}");
        let mut texts = instances("sh t/${{ matrix.a }}/${{matrix.b}}.sh", &values).unwrap();
        texts.sort();
        assert_eq!(
            texts,
            ["sh t/x/1.sh", "sh t/x/2.sh", "sh t/y/1.sh", "sh t/y/2.sh"]
        );
        assert_eq!(instances("sh t/x.sh", &values), None);
        assert_eq!(instances("sh ${{ matrix.unknown }}", &values), None);
    }

    #[test]
    fn too_many_combinations_leave_the_expression() {
        let list: Vec<String> = (0..9).map(|n| n.to_string()).collect();
        let yaml = format!(
            "strategy: {{matrix: {{a: [{0}], b: [{0}]}}}}",
            list.join(", ")
        );
        let values = of(&yaml);
        assert_eq!(instances("${{ matrix.a }}${{ matrix.b }}", &values), None);
        assert_eq!(instances("${{ matrix.a }}", &values).unwrap().len(), 9);
    }
}
