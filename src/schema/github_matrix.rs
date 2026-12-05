//! The entries of a GitHub `strategy.matrix`, and runner labels with an entry's values filled in.
use serde_yaml::{Mapping, Value};
use std::collections::BTreeSet;

/// `labels` with `${{ matrix.<key> }}` filled in from `entry`.
pub(super) fn fill_matrix(labels: &[String], entry: &Mapping) -> Vec<String> {
    labels
        .iter()
        .map(|label| {
            let mut label = label.clone();
            for (key, value) in entry {
                let (Some(key), Some(value)) = (key.as_str(), value.as_str()) else {
                    continue;
                };
                for form in [
                    format!("${{{{ matrix.{key} }}}}"),
                    format!("${{{{matrix.{key}}}}}"),
                ] {
                    label = label.replace(&form, value);
                }
            }
            label
        })
        .collect()
}

/// The entries of a GitHub matrix, as GitHub builds them: the combinations of its dimensions,
/// minus `exclude`, with each `include` merged into every combination whose original values it
/// doesn't overwrite, or added as an entry of its own. `None` when any part is an expression.
pub fn matrix_entries(matrix: &Value) -> Option<Vec<Mapping>> {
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
    combos.retain(|combo| {
        !exclude
            .iter()
            .any(|ex| ex.iter().all(|(k, v)| combo.get(k) == Some(v)))
    });
    let original: BTreeSet<String> = dims
        .iter()
        .filter_map(|(key, _)| key.as_str().map(str::to_string))
        .collect();
    let base = combos.len();
    for entry in &include {
        let mut merged = false;
        for combo in combos.iter_mut().take(base) {
            let keeps_originals = entry.iter().all(|(k, v)| {
                !k.as_str().is_some_and(|k| original.contains(k)) || combo.get(k) == Some(v)
            });
            if keeps_originals {
                for (k, v) in entry {
                    combo.insert(k.clone(), v.clone());
                }
                merged = true;
            }
        }
        if !merged {
            combos.push(entry.clone());
        }
    }
    Some(combos)
}
