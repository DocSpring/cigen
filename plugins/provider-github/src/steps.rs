//! Converts a job's own steps to GitHub steps.
use cigen::plugin::protocol::{RunStep, UsesStep, step};
use serde_yaml::{Mapping, Value};

use crate::yaml::{map_from_string_map, parse_yaml_value};

pub(crate) fn convert_run_step(run: &RunStep) -> Mapping {
    let mut mapping = Mapping::new();
    if !run.name.is_empty() {
        mapping.insert(
            Value::String("name".into()),
            Value::String(run.name.clone()),
        );
    }
    mapping.insert(
        Value::String("run".into()),
        Value::String(run.command.clone()),
    );
    if !run.env.is_empty() {
        mapping.insert(Value::String("env".into()), map_from_string_map(&run.env));
    }
    if !run.r#if.is_empty() {
        mapping.insert(Value::String("if".into()), Value::String(run.r#if.clone()));
    }
    mapping
}

pub(crate) fn convert_uses_step(uses: &UsesStep) -> Mapping {
    let mut mapping = Mapping::new();
    if !uses.name.is_empty() {
        mapping.insert(
            Value::String("name".into()),
            Value::String(uses.name.clone()),
        );
    }
    mapping.insert(
        Value::String("uses".into()),
        Value::String(uses.module.clone()),
    );
    if !uses.with.is_empty() {
        let mut with_mapping = Mapping::new();
        for (key, value) in &uses.with {
            with_mapping.insert(Value::String(key.clone()), parse_yaml_value(value));
        }
        mapping.insert(Value::String("with".into()), Value::Mapping(with_mapping));
    }
    if !uses.r#if.is_empty() {
        mapping.insert(Value::String("if".into()), Value::String(uses.r#if.clone()));
    }
    mapping
}

pub(crate) fn apply_condition(step: &mut Mapping, condition: &str) {
    let key = Value::String("if".into());
    if let Some(existing) = step.get(&key).and_then(Value::as_str) {
        // Strip ${{ }} from existing condition if present
        let existing_expr = existing
            .trim()
            .strip_prefix("${{")
            .and_then(|s| s.strip_suffix("}}"))
            .map(|s| s.trim())
            .unwrap_or(existing);
        // Combine expressions properly
        let combined = format!("({existing_expr}) && ({condition})");
        step.insert(key, Value::String(combined));
    } else {
        step.insert(
            Value::String("if".into()),
            Value::String(condition.to_string()),
        );
    }
}

pub(crate) fn step_requires_node(step_type: &step::StepType) -> bool {
    match step_type {
        step::StepType::Uses(uses) => is_node_action(&uses.module),
        _ => false,
    }
}

pub(crate) fn is_node_action(module: &str) -> bool {
    module.starts_with("actions/cache@")
        || module.starts_with("actions/download-artifact@")
        || module.starts_with("actions/upload-artifact@")
        || module.starts_with("actions/github-script@")
        || module.starts_with("actions/configure-pages@")
        || module.starts_with("actions/deploy-pages@")
        || module.starts_with("actions/setup-node@")
}
