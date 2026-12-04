//! Converts cigen steps to CircleCI steps.
use crate::yaml::parse_yaml_value;
use anyhow::{Result, anyhow};
use cigen::plugin::protocol::{CustomStep, RunStep, Step, UsesStep};
use serde_yaml::{Mapping, Value};

pub(crate) fn convert_steps_list(steps: &[Step]) -> Result<Vec<Value>> {
    let mut converted = Vec::new();
    for step in steps {
        converted.push(convert_step(step)?);
    }
    Ok(converted)
}

pub(crate) fn convert_step(step: &Step) -> Result<Value> {
    match step
        .step_type
        .as_ref()
        .ok_or_else(|| anyhow!("missing step_type"))?
    {
        cigen::plugin::protocol::step::StepType::Run(RunStep {
            name,
            command,
            env,
            r#if,
            extra,
        }) => {
            let mut run_map = Mapping::new();
            if !name.is_empty() {
                run_map.insert(Value::String("name".into()), Value::String(name.clone()));
            }
            run_map.insert(
                Value::String("command".into()),
                Value::String(command.clone()),
            );
            if !env.is_empty() {
                let mut env_map = Mapping::new();
                for (key, value) in env {
                    env_map.insert(Value::String(key.clone()), Value::String(value.clone()));
                }
                run_map.insert(Value::String("environment".into()), Value::Mapping(env_map));
            }
            if !r#if.is_empty() {
                run_map.insert(Value::String("if".into()), Value::String(r#if.clone()));
            }
            for (key, value) in extra {
                run_map.insert(Value::String(key.clone()), parse_yaml_value(value)?);
            }
            let mut wrapper = Mapping::new();
            wrapper.insert(Value::String("run".into()), Value::Mapping(run_map));
            Ok(Value::Mapping(wrapper))
        }
        cigen::plugin::protocol::step::StepType::Uses(UsesStep {
            module, with, r#if, ..
        }) => {
            let mut uses_map = Mapping::new();
            uses_map.insert(Value::String("uses".into()), Value::String(module.clone()));
            if !with.is_empty() {
                let mut with_map = Mapping::new();
                for (key, value) in with {
                    let val = parse_yaml_value(value)?;
                    with_map.insert(Value::String(key.clone()), val);
                }
                uses_map.insert(Value::String("with".into()), Value::Mapping(with_map));
            }
            if !r#if.is_empty() {
                uses_map.insert(Value::String("if".into()), Value::String(r#if.clone()));
            }
            Ok(Value::Mapping(uses_map))
        }
        cigen::plugin::protocol::step::StepType::RestoreCache(step) => {
            let mut restore_map = Mapping::new();
            if !step.name.is_empty() {
                restore_map.insert(
                    Value::String("name".into()),
                    Value::String(step.name.clone()),
                );
            }
            if !step.key.is_empty() {
                restore_map.insert(Value::String("key".into()), Value::String(step.key.clone()));
            }
            if !step.keys.is_empty() {
                restore_map.insert(
                    Value::String("keys".into()),
                    Value::Sequence(step.keys.iter().map(|k| Value::String(k.clone())).collect()),
                );
            }
            if !step.restore_keys.is_empty() {
                restore_map.insert(
                    Value::String("restore_keys".into()),
                    Value::Sequence(
                        step.restore_keys
                            .iter()
                            .map(|k| Value::String(k.clone()))
                            .collect(),
                    ),
                );
            }
            if !step.extra.is_empty() {
                for (key, value) in &step.extra {
                    let val = parse_yaml_value(value)?;
                    restore_map.insert(Value::String(key.clone()), val);
                }
            }
            let mut wrapper = Mapping::new();
            wrapper.insert(
                Value::String("restore_cache".into()),
                Value::Mapping(restore_map),
            );
            Ok(Value::Mapping(wrapper))
        }
        cigen::plugin::protocol::step::StepType::SaveCache(step) => {
            let mut save_map = Mapping::new();
            if !step.name.is_empty() {
                save_map.insert(
                    Value::String("name".into()),
                    Value::String(step.name.clone()),
                );
            }
            save_map.insert(Value::String("key".into()), Value::String(step.key.clone()));
            if !step.paths.is_empty() {
                save_map.insert(
                    Value::String("paths".into()),
                    Value::Sequence(
                        step.paths
                            .iter()
                            .map(|p| Value::String(p.clone()))
                            .collect(),
                    ),
                );
            }
            if !step.extra.is_empty() {
                for (key, value) in &step.extra {
                    let val = parse_yaml_value(value)?;
                    save_map.insert(Value::String(key.clone()), val);
                }
            }
            let mut wrapper = Mapping::new();
            wrapper.insert(Value::String("save_cache".into()), Value::Mapping(save_map));
            Ok(Value::Mapping(wrapper))
        }
        cigen::plugin::protocol::step::StepType::Custom(CustomStep { yaml, .. }) => {
            let val = parse_yaml_value(yaml)?;
            Ok(val)
        }
    }
}
