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

mod expand;
use expand::expand;

/// A job's `strategy`, as written.
#[derive(Debug, Clone, PartialEq)]
pub struct Strategy {
    pub matrix: Yaml,
    /// `fail-fast`, as written; GitHub's default is true.
    pub fail_fast: Option<Yaml>,
    /// `max-parallel`, as written; GitHub's default is every entry at once.
    pub max_parallel: Option<Yaml>,
}

/// The `strategy` context a job sees. GitHub fills it in for every job: a job without a matrix
/// sees one entry of one (https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47868417683).
pub fn strategy_context(index: usize, total: usize, fail_fast: bool, max_parallel: usize) -> Value {
    let number = |n: usize| Value::Number(n as f64);
    Value::object([
        ("fail-fast", Value::Bool(fail_fast)),
        ("job-index", number(index)),
        ("job-total", number(total)),
        ("max-parallel", number(max_parallel)),
    ])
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
    /// (`tests (a)`, `tests (linux, 20)`). An object value shows its values: `{ x: 1 }` shows
    /// as `1` (https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47868417683, a
    /// one-key object only).
    pub fn job_name(&self, job: &str) -> String {
        let values: Vec<String> = (self.values.iter())
            .map(|(_, value)| name_part(value))
            .collect();
        format!("{job} ({})", values.join(", "))
    }
}

fn name_part(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Object(object) => (object.values().map(name_part))
            .collect::<Vec<_>>()
            .join(", "),
        Value::Array(_) => expr::to_json(value).to_string(),
        other => other.to_interpolated_string(),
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

    /// `max-parallel`: the number written, or every one of the job's `total` entries at once
    /// (as `strategy.max-parallel` shows it in the run cited above).
    pub fn max_parallel(&self, scope: &Scope, total: usize) -> Result<usize> {
        let value = match &self.max_parallel {
            None => return Ok(total),
            Some(Yaml::Number(number)) => number.as_f64(),
            Some(Yaml::String(text)) => match value_of(text, scope)? {
                Value::Number(number) => Some(number),
                Value::String(text) => text.trim().parse().ok(),
                _ => None,
            },
            Some(_) => None,
        };
        match value {
            Some(number) if number >= 1.0 && number.fract() == 0.0 => Ok(number as usize),
            _ => bail!("`max-parallel` must be a whole number of at least 1"),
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
        // "A matrix will generate a maximum of 256 jobs per workflow run" (the matrix docs).
        if entries.len() > 256 {
            bail!(
                "the matrix has {} entries, and GitHub allows at most 256",
                entries.len()
            );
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

#[cfg(test)]
mod tests;
