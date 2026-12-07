//! GitHub's expansion of a matrix into its entries: the axes' combinations, `exclude` and
//! `include`.

use super::Entry;
use crate::expr::{self, Value};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// GitHub's expansion: every combination of the axes, less those an `exclude` entry matches,
/// then each `include` entry added to every combination whose original values it matches
/// (never overwriting one, though it may overwrite a value an earlier `include` added), or
/// appended as an entry of its own when it matches none.
pub(super) fn expand(matrix: &Value, order: &[String]) -> Result<Vec<Entry>> {
    let Value::Object(object) = matrix else {
        bail!(
            "the matrix must be an object, got {}",
            expr::to_json(matrix)
        );
    };
    let axes: Vec<(&String, &Vec<Value>)> = order
        .iter()
        .filter(|key| !matches!(key.as_str(), "include" | "exclude"))
        .filter_map(|key| Some((key, object.get(key)?)))
        .map(|(key, value)| match value {
            Value::Array(values) => Ok((key, values)),
            other => bail!(
                "matrix axis `{key}` must be a list, got {}",
                expr::to_json(other)
            ),
        })
        .collect::<Result<_>>()?;
    let list = |key: &str| -> Result<Vec<BTreeMap<String, Value>>> {
        match object.get(key) {
            None => Ok(Vec::new()),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| match item {
                    Value::Object(entry) => Ok(entry.clone()),
                    other => bail!(
                        "each `{key}` entry must be an object, got {}",
                        expr::to_json(other)
                    ),
                })
                .collect(),
            Some(other) => bail!("`{key}` must be a list, got {}", expr::to_json(other)),
        }
    };
    let (include, exclude) = (list("include")?, list("exclude")?);
    // GitHub fails a workflow whose `exclude` names a key that isn't one of the matrix's axes.
    for excluded in &exclude {
        if let Some(key) = excluded
            .keys()
            .find(|key| !axes.iter().any(|(axis, _)| axis == key))
        {
            bail!("`exclude` names `{key}`, which isn't a key of the matrix");
        }
    }
    let mut combinations: Vec<Vec<(String, Value)>> = if axes.is_empty() {
        Vec::new()
    } else {
        vec![Vec::new()]
    };
    for (key, values) in &axes {
        combinations = combinations
            .into_iter()
            .flat_map(|combination| {
                values.iter().map(move |value| {
                    let mut next = combination.clone();
                    next.push(((*key).clone(), value.clone()));
                    next
                })
            })
            .collect();
    }
    combinations.retain(|combination| {
        !exclude.iter().any(|excluded| {
            excluded.iter().all(|(key, value)| {
                combination
                    .iter()
                    .any(|(have, held)| have == key && held == value)
            })
        })
    });
    let original = combinations.len();
    for included in include {
        let mut matched = false;
        for combination in combinations.iter_mut().take(original) {
            let fits = included.iter().all(|(key, value)| {
                let is_axis = axes.iter().any(|(axis, _)| *axis == key);
                !is_axis
                    || combination
                        .iter()
                        .any(|(have, held)| have == key && held == value)
            });
            if fits {
                matched = true;
                for (key, value) in &included {
                    match combination.iter_mut().find(|(have, _)| have == key) {
                        Some((_, held)) => *held = value.clone(),
                        None => combination.push((key.clone(), value.clone())),
                    }
                }
            }
        }
        if !matched {
            // The axes' keys first, in the matrix's order, then the rest.
            let mut entry: Vec<(String, Value)> = (axes.iter())
                .filter_map(|(key, _)| Some(((*key).clone(), included.get(*key)?.clone())))
                .collect();
            for (key, value) in included {
                if !entry.iter().any(|(have, _)| *have == key) {
                    entry.push((key, value));
                }
            }
            combinations.push(entry);
        }
    }
    Ok(combinations
        .into_iter()
        .map(|values| Entry { values })
        .collect())
}
