//! Converts cigen commands to CircleCI commands.
use crate::context::CircleciContext;
use crate::steps::convert_steps_list;
use crate::yaml::parse_yaml_value;
use anyhow::{Context, Result};
use cigen::plugin::protocol::{CommandDefinition, CommandParameter};
use serde_yaml::{Mapping, Value};

pub(crate) fn build_commands_map(context: &CircleciContext) -> Result<Mapping> {
    let mut commands = default_commands()?;
    if crate::local_clone::any(context) {
        commands.extend(crate::local_clone::commands()?);
    }

    for (name, command) in &context.schema.commands {
        let command_value = convert_command_definition(command)?;
        commands.insert(Value::String(name.clone()), command_value);
    }

    Ok(commands)
}

/// Where the shallow checkout command's script takes the SSH preparation (`crate::ssh`).
const HOST_KEYS_MARK: &str = "CIGEN_SSH_SETUP";

pub(crate) fn default_commands() -> Result<Mapping> {
    const DEFAULT_SHALLOW_CHECKOUT: &str = include_str!("shallow_checkout.yml");
    let mut defaults: Mapping = serde_yaml::from_str(DEFAULT_SHALLOW_CHECKOUT)
        .context("Failed to parse embedded shallow checkout command")?;
    // The SSH preparation every checkout path shares goes in where the command marks it.
    let command = defaults
        .get_mut("cigen_shallow_checkout")
        .and_then(|command| command.get_mut("steps"))
        .and_then(|steps| steps.get_mut(0))
        .and_then(|step| step.get_mut("run"))
        .and_then(|run| run.get_mut("command"))
        .context("the shallow checkout command lost its script")?;
    let script = command.as_str().unwrap_or_default();
    anyhow::ensure!(
        script.matches(HOST_KEYS_MARK).count() == 1,
        "the shallow checkout command marks its SSH preparation once"
    );
    *command = script.replace(HOST_KEYS_MARK, &crate::ssh::setup()).into();
    Ok(defaults)
}

pub(crate) fn convert_command_definition(command: &CommandDefinition) -> Result<Value> {
    let mut map = Mapping::new();

    if !command.description.is_empty() {
        map.insert(
            Value::String("description".into()),
            Value::String(command.description.clone()),
        );
    }

    if !command.parameters.is_empty() {
        let mut params = Mapping::new();
        for (name, parameter) in &command.parameters {
            params.insert(
                Value::String(name.clone()),
                convert_command_parameter(parameter)?,
            );
        }
        map.insert(Value::String("parameters".into()), Value::Mapping(params));
    }

    let steps = convert_steps_list(&command.steps)?;
    map.insert(Value::String("steps".into()), Value::Sequence(steps));

    if !command.extra.is_empty() {
        for (key, value) in &command.extra {
            map.insert(Value::String(key.clone()), parse_yaml_value(value)?);
        }
    }

    Ok(Value::Mapping(map))
}

pub(crate) fn convert_command_parameter(parameter: &CommandParameter) -> Result<Value> {
    let mut map = Mapping::new();

    if !parameter.r#type.is_empty() {
        map.insert(
            Value::String("type".into()),
            Value::String(parameter.r#type.clone()),
        );
    }

    if !parameter.description.is_empty() {
        map.insert(
            Value::String("description".into()),
            Value::String(parameter.description.clone()),
        );
    }

    if !parameter.default_yaml.is_empty() {
        let default_value = parse_yaml_value(&parameter.default_yaml)?;
        map.insert(Value::String("default".into()), default_value);
    }

    if !parameter.extra.is_empty() {
        for (key, value) in &parameter.extra {
            map.insert(Value::String(key.clone()), parse_yaml_value(value)?);
        }
    }

    Ok(Value::Mapping(map))
}
