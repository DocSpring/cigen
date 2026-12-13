//! The entries of a GitHub `strategy.matrix`, and runner labels with an entry's values filled in.
use serde_yaml::{Mapping, Value};
use std::collections::BTreeSet;

mod compare;

/// `labels` with each `${{ matrix.<key> }}` filled in from `entry`: a nested key included
/// (`${{ matrix.platform.runs-on }}`), in any case (`matrix.OS`) or indexed (`matrix['os']`). A
/// label that is only the expression, whose value is a list of labels, becomes those labels. Any
/// other expression (`${{ matrix.os || 'x' }}`), or a key the entry lacks or that holds a map,
/// stays as written, so the label stays one cigen can't resolve.
pub(super) fn fill_matrix(labels: &[String], entry: &Mapping) -> Vec<String> {
    labels
        .iter()
        .flat_map(|label| match whole_list(label, entry) {
            Some(list) => list,
            None => vec![fill_label(label, entry)],
        })
        .collect()
}

/// The labels a label that is just `${{ matrix.<key> }}` names, when its value is a list of them.
fn whole_list(label: &str, entry: &Mapping) -> Option<Vec<String>> {
    let inner = crate::github_expr::whole_expression(label)?;
    match matrix_entry(inner, entry)? {
        Value::Sequence(items) => items.iter().map(scalar).collect(),
        _ => None,
    }
}

fn fill_label(label: &str, entry: &Mapping) -> String {
    let mut out = String::new();
    let mut rest = label;
    while let Some(start) = rest.find("${{") {
        let Some(len) = crate::github_expr::closing(&rest[start + 3..]) else {
            break;
        };
        let end = start + 3 + len + 2;
        out.push_str(&rest[..start]);
        let inner = rest[start + 3..end - 2].trim();
        match matrix_entry(inner, entry).and_then(scalar) {
            Some(value) => out.push_str(&value),
            None => out.push_str(&rest[start..end]),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// The value `matrix.<key>[.<key>...]` (or `matrix['<key>']`) names in `entry`, keys matched
/// ignoring case as GitHub's contexts are.
fn matrix_entry<'a>(expression: &str, entry: &'a Mapping) -> Option<&'a Value> {
    let mut rest = expression.strip_prefix("matrix")?;
    let mut value: Option<&Value> = None;
    let named = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    while !rest.is_empty() {
        let key = if let Some(after) = rest.strip_prefix('.') {
            let len = after.find(|c: char| !named(c)).unwrap_or(after.len());
            let (key, tail) = after.split_at(len);
            rest = tail;
            key
        } else {
            let after = rest.strip_prefix('[')?;
            let quote = after.chars().next().filter(|c| *c == '\'' || *c == '"')?;
            let close = after[1..].find(quote)? + 1;
            let key = &after[1..close];
            rest = after[close + 1..].strip_prefix(']')?;
            key
        };
        if key.is_empty() {
            return None;
        }
        let map = match value {
            None => entry,
            Some(value) => value.as_mapping()?,
        };
        value = Some(compare::lookup(map, &Value::String(key.to_string()))?);
    }
    value
}

/// A scalar value as text.
fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// The entries of a GitHub matrix, as GitHub builds them: the combinations of its dimensions,
/// minus `exclude`, with each `include` merged into every combination whose original values it
/// doesn't overwrite, or added as an entry of its own. `None` when any part is an expression.
pub fn matrix_entries(matrix: &Value) -> Option<Vec<Mapping>> {
    Some(
        named_entries(matrix)?
            .into_iter()
            .map(|(entry, _)| entry)
            .collect(),
    )
}

/// [`matrix_entries`], each with the keys whose values GitHub shows in its check name,
/// `<job> (<values>)`: a combination shows its dimensions in the order the matrix gives them (not
/// what an `include` merged in), and an entry an `include` adds shows each of its own keys, in its
/// order. Probed on GitHub on 13 December 2026
/// (<https://github.com/cigen-dev/matrix-name-probe/actions>).
pub fn named_entries(matrix: &Value) -> Option<Vec<(Mapping, Vec<Value>)>> {
    let matrix = matrix.as_mapping()?;
    let mut dims: Vec<(Value, Vec<Value>)> = Vec::new();
    for (key, values) in matrix {
        if matches!(key.as_str(), Some("include" | "exclude")) {
            continue;
        }
        dims.push((key.clone(), values.as_sequence()?.clone()));
    }
    let list = |key: &str| -> Option<Vec<Mapping>> {
        match matrix.get(key) {
            None => Some(Vec::new()),
            Some(Value::Sequence(items)) => items.iter().map(|i| i.as_mapping().cloned()).collect(),
            Some(_) => None,
        }
    };
    let (include, exclude) = (list("include")?, list("exclude")?);

    let mut combos: Vec<Mapping> = if dims.is_empty() {
        Vec::new()
    } else {
        vec![Mapping::new()]
    };
    for (key, values) in &dims {
        combos = combos
            .iter()
            .flat_map(|combo| {
                values.iter().map(move |value| {
                    let mut next = combo.clone();
                    next.insert(key.clone(), value.clone());
                    next
                })
            })
            .collect();
    }
    combos.retain(|combo| !exclude.iter().any(|ex| compare::matches(ex, combo)));
    // An include's keys that are the matrix's own dimensions (told by their text, ignoring case,
    // as GitHub's lookups are) filter the entries it merges into; its other keys are what it adds. A match
    // only adds those, never writing over a dimension's value.
    let original: BTreeSet<String> = dims
        .iter()
        .filter_map(|(key, _)| compare::folded(key))
        .collect();
    let base = combos.len();
    for entry in &include {
        let (filter, extra): (Mapping, Mapping) = entry
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .partition(|(k, _)| compare::folded(k).is_some_and(|k| original.contains(&k)));
        let mut merged = false;
        for combo in combos.iter_mut().take(base) {
            if compare::matches(&filter, combo) {
                for (k, v) in &extra {
                    compare::insert(combo, k, v);
                }
                merged = true;
            }
        }
        if !merged {
            combos.push(entry.clone());
        }
    }
    let shown = |index: usize, combo: &Mapping| -> Vec<Value> {
        if index < base {
            dims.iter()
                .filter(|(key, _)| combo.contains_key(key))
                .map(|(key, _)| key.clone())
                .collect()
        } else {
            combo.keys().cloned().collect()
        }
    };
    Some(
        combos
            .iter()
            .enumerate()
            .map(|(index, combo)| (combo.clone(), shown(index, combo)))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::fill_matrix;

    /// A `}}` inside a literal doesn't end the expression, so a `${{ matrix.os }}` written inside
    /// the literal is text, not a read to fill in.
    #[test]
    fn braces_in_a_literal_dont_end_the_expression() {
        let entry: serde_yaml::Mapping = serde_yaml::from_str("os: linux").unwrap();
        let fill = |label: &str| fill_matrix(&[label.to_string()], &entry);
        let literal = "${{ format('}}${{ matrix.os }}') }}";
        assert_eq!(fill(literal), [literal]);
        assert_eq!(
            fill("${{ format('{0}}}', 'x') }}-${{ matrix.os }}"),
            ["${{ format('{0}}}', 'x') }}-linux"]
        );
    }
}
