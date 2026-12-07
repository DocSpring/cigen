//! JSON in one spelling, for hashing.

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;

/// JSON with object keys sorted, so equal values always hash the same.
pub fn canonical_json(value: &impl Serialize) -> Result<String> {
    let value = sort_keys(serde_json::to_value(value)?);
    serde_json::to_string(&value).context("Failed to serialize canonical JSON")
}

fn sort_keys(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> =
                map.into_iter().map(|(k, v)| (k, sort_keys(v))).collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(entries.into_iter().collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sort_keys).collect()),
        other => other,
    }
}
