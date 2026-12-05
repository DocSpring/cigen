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

/// `entry[key]`, ignoring case as GitHub's contexts do.
pub(super) fn lookup<'a>(entry: &'a Mapping, key: &Value) -> Option<&'a Value> {
    entry.get(key).or_else(|| {
        let key = key.as_str()?;
        entry
            .iter()
            .find(|(k, _)| k.as_str().is_some_and(|k| k.eq_ignore_ascii_case(key)))
            .map(|(_, v)| v)
    })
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

/// GitHub's `==` for a literal and a value: strings ignore case, values of the same kind compare
/// as they are, and others compare as numbers (`'1' == 1`, `true == 1`). An object or array
/// never equals a literal.
fn equals(literal: &Value, value: &Value) -> bool {
    match (literal, value) {
        (Value::String(a), Value::String(b)) => a.eq_ignore_ascii_case(b),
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
