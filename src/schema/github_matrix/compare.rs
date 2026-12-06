//! How GitHub matches a matrix `include` or `exclude` entry against a combination: leaf by leaf,
//! each with the expression `==` (the runner's `MatrixBuilder`). A nested object matches when
//! each leaf it names does, so `{ node: { version: 20 } }` matches whatever else `node` holds;
//! strings compare ignoring case; values of different types compare as numbers.
use serde_yaml::{Mapping, Value};

/// Whether every leaf of `filter` equals, as GitHub compares, the value at its path in `entry`.
pub(super) fn matches(filter: &Mapping, entry: &Mapping) -> bool {
    filter
        .iter()
        .all(|(key, value)| leaves_match(value, lookup(entry, key)))
}

/// `entry[key]`, ignoring case as GitHub's contexts do (a key that isn't a string by its text).
pub(super) fn lookup<'a>(entry: &'a Mapping, key: &Value) -> Option<&'a Value> {
    entry.get(key).or_else(|| {
        let key = folded(key)?;
        entry
            .iter()
            .find(|(k, _)| folded(k).as_ref() == Some(&key))
            .map(|(_, v)| v)
    })
}

/// A key as GitHub tells keys apart: its text (`1:` and `'1':` alike), case folded as
/// [`fold`] does. `None` for a key that is a map or a list.
pub(super) fn folded(key: &Value) -> Option<String> {
    let text = match key {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => String::new(),
        _ => return None,
    };
    Some(fold(&text))
}

/// Text with its case folded as .NET's `OrdinalIgnoreCase` folds it: each character becomes its
/// simple uppercase, and a character whose uppercase is more than one character (`ß`) stays as
/// it is. So the Kelvin sign and `k` stay apart while `ſ` and `s`, or `σ` and `ς`, are the same.
pub(super) fn fold(text: &str) -> String {
    text.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(single), None) => single,
                _ => c,
            }
        })
        .collect()
}

/// Sets `key` in `entry`, replacing a key that is the same ignoring case and keeping its
/// casing, as GitHub's case-insensitive dictionaries do.
pub(super) fn insert(entry: &mut Mapping, key: &Value, value: &Value) {
    let existing = folded(key).and_then(|name| {
        entry
            .keys()
            .find(|k| folded(k).as_ref() == Some(&name))
            .cloned()
    });
    entry.insert(existing.unwrap_or_else(|| key.clone()), value.clone());
}

fn leaves_match(filter: &Value, value: Option<&Value>) -> bool {
    match filter {
        Value::Mapping(filter) => value
            .and_then(Value::as_mapping)
            .is_some_and(|value| matches(filter, value)),
        Value::Sequence(items) => items.iter().enumerate().all(|(index, item)| {
            let at = value
                .and_then(Value::as_sequence)
                .and_then(|v| v.get(index));
            leaves_match(item, at)
        }),
        Value::Tagged(tagged) => leaves_match(&tagged.value, value),
        literal => equals(literal, value.unwrap_or(&Value::Null)),
    }
}

/// GitHub's `==` for a literal and a value: strings ignore case (as [`fold`] folds it), values of the same kind compare
/// as they are, and others compare as numbers (`'1' == 1`, `true == 1`). An object or array
/// never equals a literal.
fn equals(literal: &Value, value: &Value) -> bool {
    match (literal, value) {
        (Value::String(a), Value::String(b)) => fold(a) == fold(b),
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (_, Value::Mapping(_) | Value::Sequence(_)) => false,
        _ => match (number(literal), number(value)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        },
    }
}

/// A value as GitHub's expressions turn it into a number; `None` for NaN.
fn number(value: &Value) -> Option<f64> {
    let number = match value {
        Value::Null => 0.0,
        Value::Bool(flag) => f64::from(u8::from(*flag)),
        Value::Number(number) => number.as_f64()?,
        Value::String(text) if text.trim().is_empty() => 0.0,
        Value::String(text) => text.trim().parse().ok()?,
        _ => return None,
    };
    (!number.is_nan()).then_some(number)
}
