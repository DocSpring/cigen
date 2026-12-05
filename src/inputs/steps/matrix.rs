//! The keys of a job's GitHub matrix whose every value is a plain word, so the strict grammar
//! can read `${{ matrix.<key> }}` in an argument: GitHub puts the value in before the shell
//! runs, and a plain word adds no shell syntax.

use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

/// A matrix value that's safe to paste into a script: letters, digits and `._-+/:@`.
fn plain(value: &Value) -> bool {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        _ => return false,
    };
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-+/:@".contains(c))
}

/// The plain keys of `strategy.matrix` in the job's `github:` block, its `include` entries
/// counted. None of them when the matrix is an expression or holds a shape cigen doesn't read.
pub(super) fn plain_keys(github: Option<&Mapping>) -> BTreeSet<String> {
    let Some(matrix) = github
        .and_then(|block| block.get("strategy"))
        .and_then(|strategy| strategy.get("matrix"))
    else {
        return BTreeSet::new();
    };
    let Some(matrix) = matrix.as_mapping() else {
        return BTreeSet::new();
    };
    // Each key, and whether every value it may take is plain.
    let mut keys: BTreeMap<String, bool> = BTreeMap::new();
    for (key, values) in matrix {
        let Some(key) = key.as_str() else {
            return BTreeSet::new();
        };
        match (key, values) {
            ("exclude", _) => {}
            ("include", Value::Sequence(entries)) => {
                for entry in entries {
                    let Some(entry) = entry.as_mapping() else {
                        return BTreeSet::new();
                    };
                    for (key, value) in entry {
                        let Some(key) = key.as_str() else {
                            return BTreeSet::new();
                        };
                        *keys.entry(key.to_string()).or_insert(true) &= plain(value);
                    }
                }
            }
            ("include", _) => return BTreeSet::new(),
            (key, Value::Sequence(values)) => {
                *keys.entry(key.to_string()).or_insert(true) &= values.iter().all(plain);
            }
            (key, _) => {
                keys.insert(key.to_string(), false);
            }
        }
    }
    keys.into_iter()
        .filter_map(|(key, plain)| plain.then_some(key))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::plain_keys;

    fn keys(yaml: &str) -> Vec<String> {
        let block: serde_yaml::Mapping = serde_yaml::from_str(yaml).unwrap();
        plain_keys(Some(&block)).into_iter().collect()
    }

    #[test]
    fn only_keys_whose_every_value_is_a_plain_word_are_plain() {
        assert_eq!(
            keys("strategy: {matrix: {target: [x86_64, aarch64], n: [1, 2], flag: [true]}}"),
            ["flag", "n", "target"]
        );
        assert!(keys("strategy: {matrix: {target: [x86_64, 'a; cd ..']}}").is_empty());
        assert_eq!(
            keys("strategy: {matrix: {target: [x], other: ['$(x)']}}"),
            ["target"]
        );
        assert!(
            keys("strategy: {matrix: {target: [x], include: [{target: 'y z'}]}}").is_empty(),
            "an include entry's value counts"
        );
        assert_eq!(
            keys("strategy: {matrix: {target: [x], include: [{extra: y}]}}"),
            ["extra", "target"]
        );
        assert!(keys("strategy: {matrix: '${{ fromJSON(inputs.m) }}'}").is_empty());
        assert!(keys("strategy: {matrix: {target: '${{ fromJSON(inputs.t) }}'}}").is_empty());
        assert!(keys("strategy: {matrix: {target: [x], include: '${{ x }}'}}").is_empty());
        assert!(keys("strategy: {matrix: {target: [['nested']]}}").is_empty());
    }
}
