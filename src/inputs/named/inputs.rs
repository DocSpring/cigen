//! A local action's inputs in its steps (#649): each `${{ inputs.X }}` takes the value the call
//! gives in `with:`, or else the input's `default:`, when that value is literal, so the files a
//! `run:` names through an input are hashed like any other (`cmd: sh tools/a.sh`). A `run:` that
//! takes a value cigen can't know (an expression, or an input used inside a larger expression)
//! makes the job always run. Anywhere else (an `if:`, a nested action's `with:`) such a value is
//! left as written: a nested action that runs it refuses in turn.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// A GitHub expression.
static EXPRESSION: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\$\{\{(.*?)\}\}").expect("a valid regex"));

/// An expression that's one input: `inputs.name` or `inputs['name']`.
static BARE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?i)^\s*inputs\s*(?:\.\s*([A-Za-z_][A-Za-z0-9_-]*)|\[\s*['"]([^'"]+)['"]\s*\])\s*$"#,
    )
    .expect("a valid regex")
});

/// An expression that reads an input in any other way.
static READS_INPUTS: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\binputs\b").expect("a valid regex"));

/// What a `run:` refuses with.
pub(super) const WHY: &str = "runs a `run:` with an input whose value cigen can't know (an expression, \
                              or an input used inside a larger expression)";

/// Each input's value, by its name lowercased (GitHub's names are case-insensitive): the call's
/// `with:` value, else the default, else empty.
pub(super) fn values(metadata: &Value, with: Option<&Value>) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    if let Some(Value::Object(inputs)) = metadata.get("inputs") {
        for (name, input) in inputs {
            let default = input.get("default").map(scalar).unwrap_or_default();
            values.insert(name.to_lowercase(), default);
        }
    }
    if let Some(Value::Object(with)) = with {
        for (name, value) in with {
            values.insert(name.to_lowercase(), scalar(value));
        }
    }
    values
}

/// `steps` with each input a literal value replaces, or `Err` when a `run:` takes one cigen
/// can't know.
pub(super) fn substituted(
    steps: &Value,
    values: &BTreeMap<String, String>,
) -> Result<Value, &'static str> {
    walk(steps, values, false)
}

fn walk(
    value: &Value,
    values: &BTreeMap<String, String>,
    run: bool,
) -> Result<Value, &'static str> {
    Ok(match value {
        Value::String(text) => Value::String(text_substituted(text, values, run)?),
        Value::Array(items) => Value::Array(
            (items.iter())
                .map(|item| walk(item, values, false))
                .collect::<Result<_, _>>()?,
        ),
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                out.insert(key.clone(), walk(item, values, key == "run")?);
            }
            Value::Object(out)
        }
        other => other.clone(),
    })
}

fn text_substituted(
    text: &str,
    values: &BTreeMap<String, String>,
    run: bool,
) -> Result<String, &'static str> {
    let mut unknown = false;
    let out = EXPRESSION.replace_all(text, |found: &regex::Captures| {
        let inner = &found[1];
        if let Some(name) = BARE
            .captures(inner)
            .and_then(|bare| bare.get(1).or(bare.get(2)))
        {
            let value = values
                .get(&name.as_str().to_lowercase())
                .cloned()
                .unwrap_or_default();
            if !value.contains("${{") {
                return value;
            }
            unknown = true;
        } else if READS_INPUTS.is_match(inner) {
            unknown = true;
        }
        found[0].to_string()
    });
    if run && unknown {
        return Err(WHY);
    }
    Ok(out.into_owned())
}

/// A YAML scalar as GitHub passes it: a string as it is, a number or boolean as written.
fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests;
