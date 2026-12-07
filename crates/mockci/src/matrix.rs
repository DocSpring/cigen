//! GitHub's own matrix (`strategy.matrix`): the entries a job runs once each, from the matrix's
//! axes, `include` and `exclude`, as written or from an expression (`fromJson` of a job's output).
//!
//! GitHub evaluates a job's `if` before its `strategy`: a job whose `if` is false skips without
//! the matrix being read, even when the expression would fail
//! (https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47848620621). A matrix that
//! can't be evaluated (`fromJson('')` of a skipped job's output), or that has no entries, gets
//! the job no entries at all, and the job fails
//! (https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47848620773,
//! https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47849113038).

use crate::expr::{self, Scope, Value};
use anyhow::{Context, Result, bail};
use serde_yaml::Value as Yaml;
use std::collections::BTreeMap;

/// A job's `strategy`, as written.
#[derive(Debug, Clone, PartialEq)]
pub struct Strategy {
    pub matrix: Yaml,
    /// `fail-fast`, as written; GitHub's default is true.
    pub fail_fast: Option<Yaml>,
}

/// One entry: its values, each key in the order the matrix wrote it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub values: Vec<(String, Value)>,
}

impl Entry {
    /// The `matrix` context the entry's job sees.
    pub fn context(&self) -> Value {
        Value::object(self.values.iter().cloned())
    }

    /// GitHub's name for the entry's job: the job's name, then its values in parentheses
    /// (`tests (a)`, `tests (linux, 20)`).
    pub fn job_name(&self, job: &str) -> String {
        let values: Vec<String> = (self.values.iter())
            .map(|(_, value)| match value {
                Value::String(text) => text.clone(),
                Value::Array(_) | Value::Object(_) => expr::to_json(value).to_string(),
                other => other.to_interpolated_string(),
            })
            .collect();
        format!("{job} ({})", values.join(", "))
    }
}

impl Strategy {
    /// Whether one entry failing cancels the others that haven't finished.
    pub fn fail_fast(&self, scope: &Scope) -> Result<bool> {
        match &self.fail_fast {
            None => Ok(true),
            Some(Yaml::Bool(value)) => Ok(*value),
            Some(Yaml::String(text)) => Ok(value_of(text, scope)?.is_truthy()),
            Some(other) => bail!("`fail-fast` must be a boolean or an expression, got {other:?}"),
        }
    }

    /// The matrix's entries, or why GitHub would fail the job without running any.
    pub fn entries(&self, scope: &Scope) -> Result<Vec<Entry>> {
        let matrix = match &self.matrix {
            Yaml::String(text) => value_of(text, scope)?,
            Yaml::Mapping(map) => {
                let mut evaluated = Vec::new();
                for (key, value) in map {
                    let key = key.as_str().context("a matrix key must be a string")?;
                    evaluated.push((key.to_string(), yaml_value(value, scope)?));
                }
                Value::Object(evaluated.into_iter().collect())
            }
            other => bail!("`strategy.matrix` must be a mapping or an expression, got {other:?}"),
        };
        let order = key_order(&self.matrix, &matrix);
        let entries = expand(&matrix, &order)?;
        if entries.is_empty() {
            bail!("the matrix has no entries");
        }
        Ok(entries)
    }
}

/// A string from the workflow: an expression's value when it's one `${{ }}` alone, otherwise
/// the text with its expressions put in.
fn value_of(text: &str, scope: &Scope) -> Result<Value> {
    let trimmed = text.trim();
    if let Some(inner) = trimmed
        .strip_prefix("${{")
        .and_then(|rest| rest.strip_suffix("}}"))
        .filter(|inner| !inner.contains("${{"))
    {
        return expr::value(inner, scope).with_context(|| format!("evaluating `{trimmed}`"));
    }
    Ok(Value::string(expr::interpolate(text, scope)?))
}

/// A matrix value as written: lists and mappings kept, each string evaluated.
fn yaml_value(value: &Yaml, scope: &Scope) -> Result<Value> {
    Ok(match value {
        Yaml::Null => Value::Null,
        Yaml::Bool(value) => Value::Bool(*value),
        Yaml::Number(number) => Value::Number(number.as_f64().context("a matrix number")?),
        Yaml::String(text) => value_of(text, scope)?,
        Yaml::Sequence(items) => Value::Array(
            items
                .iter()
                .map(|item| yaml_value(item, scope))
                .collect::<Result<_>>()?,
        ),
        Yaml::Mapping(map) => {
            let mut object = BTreeMap::new();
            for (key, item) in map {
                let key = key.as_str().context("a matrix key must be a string")?;
                object.insert(key.to_string(), yaml_value(item, scope)?);
            }
            Value::Object(object)
        }
        Yaml::Tagged(tagged) => yaml_value(&tagged.value, scope)?,
    })
}

/// The matrix's keys in the order they were written, where mockci can tell (a mapping in the
/// workflow); an expression's object has its keys sorted, as mockci's values keep them.
fn key_order(written: &Yaml, matrix: &Value) -> Vec<String> {
    match written {
        Yaml::Mapping(map) => map
            .keys()
            .filter_map(|key| key.as_str().map(str::to_string))
            .collect(),
        _ => match matrix {
            Value::Object(object) => object.keys().cloned().collect(),
            _ => Vec::new(),
        },
    }
}

/// GitHub's expansion: every combination of the axes, less those an `exclude` entry matches,
/// then each `include` entry added to every combination whose original values it matches
/// (never overwriting one, though it may overwrite a value an earlier `include` added), or
/// appended as an entry of its own when it matches none.
fn expand(matrix: &Value, order: &[String]) -> Result<Vec<Entry>> {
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

#[cfg(test)]
mod tests;
