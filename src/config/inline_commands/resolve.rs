//! The value of each parameter of a command with `- modules:`, for one call, checked against
//! what the command declares before anything is put into the job: once inlined, no provider
//! sees the declaration, so a boolean given `maybe` would reach CI as text (#454 review).

use crate::schema::{CommandDefinition, CommandParameter, JobMatrix, MatrixScalar};
use crate::templates::{self, Rules};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// Each declared parameter's value: the one given, else its default.
pub(super) fn resolve(
    command: &CommandDefinition,
    given: &Mapping,
    circleci: bool,
    matrix: Option<&JobMatrix>,
) -> Result<BTreeMap<String, Value>, String> {
    for key in given.keys() {
        let key = key.as_str().unwrap_or_default();
        if !command.parameters.contains_key(key) {
            let declared: Vec<&str> = command.parameters.keys().map(String::as_str).collect();
            return Err(format!(
                "it has no parameter `{key}` (it declares: {})",
                if declared.is_empty() {
                    "none".to_string()
                } else {
                    declared.join(", ")
                }
            ));
        }
    }
    let mut values = BTreeMap::new();
    for (parameter, declared) in &command.parameters {
        if declared.parameter_type.as_deref() == Some("steps") {
            return Err(format!(
                "its parameter `{parameter}` takes steps, which a command with `- modules:` can't"
            ));
        }
        let value = match (given.get(parameter.as_str()), &declared.default) {
            (Some(value), _) | (None, Some(value)) => value.clone(),
            (None, None) => {
                return Err(format!(
                    "it needs a value for parameter `{parameter}`, which has no default"
                ));
            }
        };
        // A value that's wholly one matrix key is filled per instance later, keeping each
        // value's type: each of the key's values is checked.
        match matrix_values(&value, matrix) {
            Some(each) => {
                for one in &each {
                    check(parameter, declared, one)?;
                }
            }
            None => check(parameter, declared, &value)?,
        }
        if circleci && let Value::String(text) = &value {
            untagged(parameter, text)?;
        }
        values.insert(parameter.clone(), value);
    }
    Ok(values)
}

/// Whether `value` is what the parameter's `type` (and `enum`) allow.
fn check(parameter: &str, declared: &CommandParameter, value: &Value) -> Result<(), String> {
    if matches!(value, Value::Sequence(_) | Value::Mapping(_) | Value::Null) {
        return Err(format!(
            "parameter `{parameter}` must be a string, number or boolean"
        ));
    }
    let shown = || shown(value);
    let kind = declared.parameter_type.as_deref();
    let fits = match kind {
        Some("boolean") => value.is_bool(),
        Some("integer") => value.as_i64().is_some() || value.as_u64().is_some(),
        Some("string") => value.is_string(),
        Some("env_var_name") => value.as_str().is_some_and(env_var_name),
        Some("enum") | None | Some(_) => true,
    };
    if !fits {
        let kind = kind.unwrap_or_default();
        let quote = match kind {
            "string" => " (quote it to give text)",
            _ => "",
        };
        return Err(format!(
            "parameter `{parameter}` is of type {kind}, and `{}` isn't one{quote}",
            shown()
        ));
    }
    if let Some(Value::Sequence(allowed)) = declared.extra.get("enum")
        && !allowed.contains(value)
    {
        let allowed: Vec<String> = allowed.iter().map(self::shown).collect();
        return Err(format!(
            "parameter `{parameter}` must be one of {}, not `{}`",
            allowed.join(", "),
            shown()
        ));
    }
    Ok(())
}

/// What CircleCI would make of the value once it's in the job: a `<<` it can't read as a tag
/// fails the pipeline, and `<< parameters.y >>` would read the job's own parameter. Its
/// `pipeline.*` and `matrix.*` tags are what a native command passes on, and stay.
fn untagged(parameter: &str, text: &str) -> Result<(), String> {
    if templates::untagged(text).is_some() {
        return Err(format!(
            "parameter `{parameter}`'s value `{text}` holds a `<<` CircleCI can't read as a tag \
             once it's in the job; write `\\<<` for a literal `<<`"
        ));
    }
    if let Some(inner) = templates::named(text, Rules::CircleCi)
        .into_iter()
        .find(|inner| inner.starts_with("parameters."))
    {
        return Err(format!(
            "parameter `{parameter}`'s value `{text}` holds `<< {inner} >>`, which would read the \
             job's own parameter once it's in the job"
        ));
    }
    Ok(())
}

/// The values of the matrix key `value` wholly is (`${{ matrix.k }}` or `<< matrix.k >>`), when
/// the job's matrix has that key.
fn matrix_values(value: &Value, matrix: Option<&JobMatrix>) -> Option<Vec<Value>> {
    let text = value.as_str()?.trim();
    let inner = text
        .strip_prefix("${{")
        .and_then(|rest| rest.strip_suffix("}}"))
        .or_else(|| {
            text.strip_prefix("<<")
                .and_then(|rest| rest.strip_suffix(">>"))
        })?;
    let key = inner.trim().strip_prefix("matrix.")?;
    let scalars: Vec<&MatrixScalar> = match matrix? {
        JobMatrix::Dimensions(dimensions) => dimensions.get(key)?.iter().collect(),
        JobMatrix::Explicit(rows) => rows.iter().filter_map(|row| row.get(key)).collect(),
    };
    if scalars.is_empty() {
        return None;
    }
    Some(
        scalars
            .into_iter()
            .map(|scalar| serde_yaml::to_value(scalar).unwrap_or(Value::Null))
            .collect(),
    )
}

fn env_var_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|rest| rest.is_ascii_alphanumeric() || rest == '_')
}

/// A scalar as YAML shows it.
pub(super) fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}
