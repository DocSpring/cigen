//! A config step as the protocol step a provider receives.

use crate::plugin::protocol::{
    self, CustomStep, RestoreCacheStep, RunStep, SaveCacheStep, Step, UsesStep,
};
use crate::schema;
use serde_yaml::Value;
use std::collections::BTreeMap;

/// A config step as the plugin protocol carries it.
pub fn step_to_proto(step: &schema::Step) -> Step {
    match step {
        schema::Step::Run(run) => Step {
            step_type: Some(protocol::step::StepType::Run(run_step_to_proto(run))),
        },
        schema::Step::Uses(uses) => Step {
            step_type: Some(protocol::step::StepType::Uses(UsesStep {
                name: uses.name.clone().unwrap_or_default(),
                module: uses.uses.clone(),
                with: uses
                    .with
                    .iter()
                    .map(|(k, v)| (k.clone(), serialize_value(v)))
                    .collect(),
                r#if: uses.condition.clone().unwrap_or_default(),
                extra: value_map_to_strings(&uses.extra),
            })),
        },
        schema::Step::RestoreCache { restore_cache } => {
            // CircleCI takes `key` or `keys`; a step with `keys` gets only those.
            let key = restore_cache.key.clone().unwrap_or_default();
            Step {
                step_type: Some(protocol::step::StepType::RestoreCache(RestoreCacheStep {
                    name: restore_cache.name.clone().unwrap_or_default(),
                    key,
                    keys: restore_cache.keys.clone(),
                    restore_keys: restore_cache.restore_keys.clone(),
                    extra: restore_cache
                        .extra
                        .iter()
                        .map(|(k, v)| (k.clone(), serialize_value(v)))
                        .collect(),
                })),
            }
        }
        schema::Step::SaveCache { save_cache } => Step {
            step_type: Some(protocol::step::StepType::SaveCache(SaveCacheStep {
                name: save_cache.name.clone().unwrap_or_default(),
                key: save_cache.key.clone().unwrap_or_default(),
                paths: save_cache.paths.clone(),
                extra: save_cache
                    .extra
                    .iter()
                    .map(|(k, v)| (k.clone(), serialize_value(v)))
                    .collect(),
            })),
        },
        schema::Step::Modules { .. } => {
            unreachable!(
                "`expand_jobs` replaces every `- modules:` step, and validation refuses the rest"
            )
        }
        schema::Step::Custom(value) => {
            let kind = step_kind(value);
            let mut value = value.clone();
            without_branch_trust(&mut value);
            Step {
                step_type: Some(protocol::step::StepType::Custom(CustomStep {
                    kind,
                    yaml: serialize_value(&value),
                })),
            }
        }
    }
}

/// Takes `trust_inputs` off each `run:` or `uses:` step inside a CircleCI `when:` or `unless:`
/// (#768): it's cigen's own key, as on a step at the top, and never reaches the provider. The
/// config check refuses it anywhere else in the step.
fn without_branch_trust(step: &mut Value) {
    let Value::Mapping(map) = step else {
        return;
    };
    if map.len() != 1 {
        return;
    }
    let Some((name, body)) = map.iter_mut().next() else {
        return;
    };
    if !matches!(name.as_str(), Some("when" | "unless")) {
        return;
    }
    let Some(Value::Sequence(steps)) = body.get_mut("steps") else {
        return;
    };
    for inner in steps {
        if let Value::Mapping(inner_map) = inner
            && (inner_map.contains_key("run") || inner_map.contains_key("uses"))
        {
            inner_map.remove("trust_inputs");
        }
        without_branch_trust(inner);
    }
}

/// A run step's keys can sit beside `run:` (GitHub style) or inside it (CircleCI style); both
/// end up in one protocol step. A key given in both places takes the value inside `run:`.
fn run_step_to_proto(step: &schema::RunStep) -> RunStep {
    let mut name = step.name.clone().unwrap_or_default();
    let mut env: BTreeMap<String, String> = step.env.clone();
    let mut condition = step.condition.clone().unwrap_or_default();
    let mut extra = value_map_to_strings(&step.extra);
    let command = match &step.run {
        schema::RunCommand::Command(command) => command.clone(),
        schema::RunCommand::Options(options) => {
            if let Some(inner) = &options.name {
                name = inner.clone();
            }
            env.extend(options.env.clone());
            if let Some(inner) = &options.condition {
                condition = inner.clone();
            }
            extra.extend(value_map_to_strings(&options.extra));
            options.command.clone()
        }
    };
    RunStep {
        name,
        command,
        env,
        r#if: condition,
        extra,
    }
}

fn value_map_to_strings(map: &BTreeMap<String, Value>) -> BTreeMap<String, String> {
    map.iter()
        .map(|(k, v)| (k.clone(), serialize_value(v)))
        .collect()
}

fn step_kind(value: &Value) -> String {
    match value {
        Value::Mapping(map) => map
            .keys()
            .next()
            .and_then(|k| k.as_str())
            .unwrap_or("custom")
            .to_string(),
        Value::String(s) => s.clone(),
        _ => "custom".to_string(),
    }
}

/// `value` as YAML text, without the document's final newline, unless that newline belongs to the
/// value (#772): a block scalar (`|`) at the end of the text keeps its own newline, so the text
/// parses back to exactly `value`.
pub(super) fn serialize_value(value: &Value) -> String {
    let Ok(text) = serde_yaml::to_string(value) else {
        return String::new();
    };
    let trimmed = text
        .strip_suffix('\n')
        .map(|rest| rest.strip_suffix('\r').unwrap_or(rest));
    match trimmed {
        Some(trimmed) if serde_yaml::from_str::<Value>(trimmed).ok().as_ref() == Some(value) => {
            trimmed.to_string()
        }
        _ => text,
    }
}

pub(super) fn mapping_to_string_map(mapping: &serde_yaml::Mapping) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    for (key, value) in mapping {
        if let Some(key_str) = key.as_str() {
            result.insert(key_str.to_string(), serialize_value(value));
        }
    }
    result
}
