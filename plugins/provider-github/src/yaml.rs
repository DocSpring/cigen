//! YAML and diagnostic helpers.
use cigen::plugin::protocol::{Diagnostic, diagnostic};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

pub(crate) fn parse_yaml_value(input: &str) -> Value {
    serde_yaml::from_str(input).unwrap_or_else(|_| Value::String(input.to_string()))
}

pub(crate) fn map_from_string_map(map: &BTreeMap<String, String>) -> Value {
    let mut mapping = Mapping::new();
    for (key, value) in map {
        mapping.insert(Value::String(key.clone()), Value::String(value.clone()));
    }
    Value::Mapping(mapping)
}

pub(crate) fn make_diagnostic(workflow: &str, error: anyhow::Error) -> Diagnostic {
    Diagnostic {
        level: diagnostic::Level::Error as i32,
        code: "GITHUB_GENERATE_ERROR".to_string(),
        title: format!("Failed to generate workflow '{workflow}'"),
        message: format!("{error:#}"),
        fix_hint: String::new(),
        loc: None,
    }
}
