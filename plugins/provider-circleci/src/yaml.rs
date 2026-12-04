//! YAML and diagnostic helpers.
use anyhow::{Context, Result};
use serde_yaml::Value;

pub(crate) fn parse_yaml_value(content: &str) -> Result<Value> {
    serde_yaml::from_str(content).with_context(|| format!("Failed to parse YAML: {content}"))
}

pub(crate) fn make_diagnostic(
    code: &str,
    error: anyhow::Error,
) -> cigen::plugin::protocol::Diagnostic {
    cigen::plugin::protocol::Diagnostic {
        level: cigen::plugin::protocol::diagnostic::Level::Error as i32,
        code: code.to_string(),
        title: "CircleCI generation failed".to_string(),
        message: error.to_string(),
        fix_hint: String::new(),
        loc: None,
    }
}

/// `- run: { name, command[, when] }`.
pub(crate) fn run_step(name: &str, command: &str, when: Option<&str>) -> Value {
    let mut run = serde_yaml::Mapping::new();
    run.insert("name".into(), name.into());
    run.insert("command".into(), command.into());
    if let Some(when) = when {
        run.insert("when".into(), when.into());
    }
    single("run", Value::Mapping(run))
}

/// A one-key mapping: `{ key: value }`, the shape of a step or a workflow job entry.
pub(crate) fn single(key: &str, value: Value) -> Value {
    let mut map = serde_yaml::Mapping::new();
    map.insert(key.into(), value);
    Value::Mapping(map)
}
