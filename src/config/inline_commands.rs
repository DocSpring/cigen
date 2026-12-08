//! A command whose steps hold `- modules:` (#436) is put into each job that uses it, its
//! parameters filled in, before the job's modules are placed: the modules a job lists differ from
//! job to job, so such a command can't be one shared CircleCI command. Every other command stays
//! as it was written, rendered by its provider. Commands are filled as the GitHub provider fills
//! them (`<< parameters.x >>`, a whole-value template keeping its type), and checked first: a
//! parameter the command doesn't declare, or a required one not given, fails naming the command
//! and the job before anything is put in.

use super::{ConfigError, ErrorCode};
use crate::schema::{CigenConfig, CommandDefinition, Step};
use crate::templates::{self, Rules};
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Puts each command holding `- modules:` into the jobs that use it, and drops it from
/// `config.commands`. Returns the problems found.
pub(super) fn inline(config: &mut CigenConfig) -> Vec<ConfigError> {
    let placing: BTreeSet<String> = config
        .commands
        .iter()
        .filter(|(_, command)| command.steps.iter().any(is_marker))
        .map(|(name, _)| name.clone())
        .collect();
    if placing.is_empty() {
        return Vec::new();
    }
    let mut errors = Vec::new();
    for (name, command) in &config.commands {
        for called in command
            .steps
            .iter()
            .filter_map(|step| call(step).map(|(called, _)| called))
        {
            if placing.contains(&called) {
                errors.push(
                    ConfigError::new(
                        ErrorCode::ModulePlacement,
                        format!("command `{name}` uses command `{called}`, which has a `- modules:` step"),
                    )
                    .at(&["commands", name, "steps"])
                    .suggest(format!(
                        "Use `{called}` in a job's own `steps:`: cigen puts its steps, with the job's modules, into the job."
                    )),
                );
            }
        }
    }
    let commands: BTreeMap<String, CommandDefinition> = placing
        .iter()
        .filter_map(|name| {
            config
                .commands
                .remove(name)
                .map(|command| (name.clone(), command))
        })
        .collect();
    for (job_id, job) in &mut config.jobs {
        let workflow = job.workflow.clone().unwrap_or_default();
        let lists_modules = !job.modules.is_empty();
        let mut steps = Vec::with_capacity(job.steps.len());
        for (index, step) in std::mem::take(&mut job.steps).into_iter().enumerate() {
            let Some((name, given)) = call(&step).filter(|(name, _)| commands.contains_key(name))
            else {
                steps.push(step);
                continue;
            };
            let index = index.to_string();
            let at = [
                "workflows",
                workflow.as_str(),
                "jobs",
                job_id.as_str(),
                "steps",
                index.as_str(),
            ];
            if !lists_modules {
                // As a job's own `- modules:` step with no modules is.
                errors.push(
                    ConfigError::new(
                        ErrorCode::ModulePlacement,
                        format!(
                            "job `{job_id}` uses command `{name}`, which has a `- modules:` step, but lists no modules"
                        ),
                    )
                    .at(&at)
                    .suggest("List the modules under the job's `modules:`, or use a command without `- modules:`."),
                );
                continue;
            }
            match expand(&name, &commands[&name], &given) {
                Ok(inlined) => steps.extend(inlined),
                Err(message) => errors.push(
                    ConfigError::new(
                        ErrorCode::InvalidValue,
                        format!("job `{job_id}` uses command `{name}`: {message}"),
                    )
                    .at(&at),
                ),
            }
        }
        job.steps = steps;
    }
    errors
}

fn is_marker(step: &Step) -> bool {
    matches!(step, Step::Modules { .. })
}

/// `- name` or `- name: { parameter: value }`: a call of a command, with its values.
fn call(step: &Step) -> Option<(String, Mapping)> {
    match step {
        Step::Custom(Value::String(name)) => Some((name.clone(), Mapping::new())),
        Step::Custom(Value::Mapping(mapping)) if mapping.len() == 1 => {
            let (key, value) = mapping.iter().next()?;
            let given = match value {
                Value::Mapping(given) => given.clone(),
                Value::Null => Mapping::new(),
                _ => return None,
            };
            Some((key.as_str()?.to_string(), given))
        }
        _ => None,
    }
}

/// The command's steps for one call, its parameters filled in.
fn expand(name: &str, command: &CommandDefinition, given: &Mapping) -> Result<Vec<Step>, String> {
    let values = resolve(command, given)?;
    command
        .steps
        .iter()
        .map(|step| {
            if is_marker(step) {
                return Ok(step.clone());
            }
            let mut value = serde_yaml::to_value(step).map_err(|error| error.to_string())?;
            substitute(&mut value, &values)?;
            serde_yaml::from_value(value).map_err(|error| {
                format!("a step of command `{name}` can't be read once filled in: {error}")
            })
        })
        .collect()
}

/// The value of each parameter the command declares, for one call.
fn resolve(
    command: &CommandDefinition,
    given: &Mapping,
) -> Result<BTreeMap<String, Value>, String> {
    for key in given.keys() {
        let key = key.as_str().unwrap_or_default();
        if !command.parameters.contains_key(key) {
            let declared: Vec<&str> = command.parameters.keys().map(String::as_str).collect();
            return Err(format!(
                "it has no parameter `{key}` (it declares: {})",
                if declared.is_empty() {
                    "none".to_string()
                } else {
                    declared.join(", ")
                }
            ));
        }
    }
    let mut values = BTreeMap::new();
    for (parameter, declared) in &command.parameters {
        if declared.parameter_type.as_deref() == Some("steps") {
            return Err(format!(
                "its parameter `{parameter}` takes steps, which a command with `- modules:` can't"
            ));
        }
        let value = match (given.get(parameter.as_str()), &declared.default) {
            (Some(value), _) | (None, Some(value)) => value.clone(),
            (None, None) => {
                return Err(format!(
                    "it needs a value for parameter `{parameter}`, which has no default"
                ));
            }
        };
        if matches!(value, Value::Sequence(_) | Value::Mapping(_) | Value::Null) {
            return Err(format!(
                "parameter `{parameter}` must be a string, number or boolean"
            ));
        }
        if let Some(Value::Sequence(allowed)) = declared.extra.get("enum")
            && !allowed.contains(&value)
        {
            return Err(format!(
                "parameter `{parameter}` must be one of {allowed:?}"
            ));
        }
        values.insert(parameter.clone(), value);
    }
    Ok(values)
}

/// `value` with each `<< parameters.x >>` filled in. A string that's only a template takes the
/// value itself, so `true` stays a boolean. Other templates (`<< pipeline.x >>`) stay for the
/// provider, and a parameter the command doesn't declare is an error.
fn substitute(value: &mut Value, values: &BTreeMap<String, Value>) -> Result<(), String> {
    match value {
        Value::String(text) => {
            if text.contains("\\<<") {
                return Err(format!(
                    "its step text `{text}` escapes `<<` (`\\<<`), which cigen can't put into a job unchanged"
                ));
            }
            if let Some(whole) = whole_parameter(text).and_then(|name| values.get(name)) {
                *value = whole.clone();
                return Ok(());
            }
            *text = templates::fill(text, Rules::GitHub, |inner| {
                match inner.strip_prefix("parameters.") {
                    Some(name) => values
                        .get(name)
                        .map(scalar_text)
                        .ok_or_else(|| format!("`<< {inner} >>` isn't one of its parameters")),
                    None => Ok(format!("<< {inner} >>")),
                }
            })?;
        }
        Value::Sequence(items) => {
            for item in items {
                substitute(item, values)?;
            }
        }
        Value::Mapping(mapping) => {
            for (_, item) in mapping.iter_mut() {
                substitute(item, values)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn whole_parameter(text: &str) -> Option<&str> {
    text.trim()
        .strip_prefix("<<")?
        .strip_suffix(">>")?
        .trim()
        .strip_prefix("parameters.")
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}
