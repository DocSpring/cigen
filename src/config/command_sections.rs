//! CircleCI's section tags in a command's steps (#812): `<<# parameters.x >>…<</ parameters.x >>`,
//! and the inverted `<<^ parameters.x >>`. cigen reads a step under each value its calls pass
//! (`inputs::steps::parameters`), which it can only do for a flat section around a boolean
//! parameter of the command whose every call has a value for it. Anything else is refused here,
//! with the step it's in, before CircleCI sees it (`templates::sections`):
//!
//! - a section that isn't closed, closes another, sits inside another, or holds a `<<` cigen
//!   doesn't read as a tag;
//! - a section around a parameter the command doesn't declare, or one that isn't a boolean;
//! - a section in a job's own steps: only a command has parameters;
//! - a call that doesn't pass a section's parameter when the parameter has no default.

use super::code::ErrorCode;
use super::command_calls::called;
use super::error::ConfigError;
use crate::schema::{CigenConfig, CommandDefinition, Step};
use crate::templates::sections;
use serde_yaml::Value;
use std::collections::BTreeSet;

/// Every section tag cigen can't read, in a config that generates for CircleCI. Under GitHub's
/// rules `<<#` is the shell's. Run before commands are inlined, so the key paths are the steps
/// as written.
pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    if !config
        .providers
        .iter()
        .any(|provider| provider == "circleci")
    {
        return errors;
    }
    for (name, command) in &config.commands {
        let mut needed = BTreeSet::new();
        for (index, step) in command.steps.iter().enumerate() {
            let at = path(&["commands", name, "steps", &index.to_string()]);
            let owner = format!("step {index} of command `{name}`");
            for text in strings(step) {
                match sections::check(&text) {
                    Ok(names) => {
                        for parameter in names {
                            match declared(command, parameter) {
                                Ok(true) => {}
                                Ok(false) => {
                                    needed.insert(parameter.to_string());
                                }
                                Err(why) => {
                                    errors.push(error(format!("{owner}: {why}"), &at));
                                }
                            }
                        }
                    }
                    Err(why) => errors.push(error(format!("{owner}: {why}"), &at)),
                }
            }
        }
        if !needed.is_empty() {
            calls_without(config, name, &needed, &mut errors);
        }
    }
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for (list, steps) in super::when_skipped::step_lists(job) {
            for (index, step) in steps.iter().enumerate() {
                let mut at: Vec<String> = ["workflows", workflow, "jobs", id]
                    .iter()
                    .chain(list)
                    .map(ToString::to_string)
                    .collect();
                at.push(index.to_string());
                let tagged = strings(step)
                    .into_iter()
                    .find(|text| !crate::templates::section_names(text).is_empty());
                if let Some(text) = tagged {
                    errors.push(error(
                        format!(
                            "step {index} of job `{id}` has a section tag (`{}`), but a job has no parameters for it to read; move the step into a command with a boolean parameter",
                            text.lines().next().unwrap_or_default()
                        ),
                        &at,
                    ));
                }
            }
        }
    }
    errors
}

/// Whether `parameter` is a boolean of `command` with a default (`Ok(true)`) or without one
/// (`Ok(false)`), or why a section can't be around it.
fn declared(command: &CommandDefinition, parameter: &str) -> Result<bool, String> {
    let Some(declared) = command.parameters.get(parameter) else {
        return Err(format!(
            "a section is around `parameters.{parameter}`, which the command doesn't declare; add it under `parameters:` with `type: boolean`"
        ));
    };
    if declared.parameter_type.as_deref() != Some("boolean") {
        let kind = declared
            .parameter_type
            .as_deref()
            .unwrap_or("parameter with no type");
        return Err(format!(
            "a section is around `parameters.{parameter}`, a {kind}; CircleCI renders a section by a boolean, so declare it `type: boolean`"
        ));
    }
    Ok(declared.default.is_some())
}

/// Each call of `command` that doesn't pass one of `needed`, a parameter a section reads that has
/// no default.
fn calls_without(
    config: &CigenConfig,
    command: &str,
    needed: &BTreeSet<String>,
    errors: &mut Vec<ConfigError>,
) {
    let mut lists: Vec<(String, Vec<String>, &[Step])> = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for (list, steps) in super::when_skipped::step_lists(job) {
            let at = ["workflows", workflow, "jobs", id]
                .iter()
                .chain(list)
                .map(ToString::to_string)
                .collect();
            lists.push((format!("job `{id}`"), at, steps));
        }
    }
    for (name, other) in &config.commands {
        lists.push((
            format!("command `{name}`"),
            path(&["commands", name, "steps"]),
            &other.steps,
        ));
    }
    for (owner, at, steps) in lists {
        for (index, step) in steps.iter().enumerate() {
            let mut at = at.clone();
            at.push(index.to_string());
            if let Ok(value) = serde_yaml::to_value(step) {
                call(&value, command, needed, &owner, at, errors);
            }
        }
    }
}

/// Checks the call in `step`, and the steps of a `when:` or `unless:` inside it.
fn call(
    step: &Value,
    command: &str,
    needed: &BTreeSet<String>,
    owner: &str,
    at: Vec<String>,
    errors: &mut Vec<ConfigError>,
) {
    let Some((name, given)) = called(step) else {
        return;
    };
    if matches!(name, "when" | "unless")
        && let Some(Value::Sequence(steps)) = given.and_then(|given| given.get("steps"))
    {
        for (index, inner) in steps.iter().enumerate() {
            let mut at = at.clone();
            at.extend([name.to_string(), "steps".to_string(), index.to_string()]);
            call(inner, command, needed, owner, at, errors);
        }
        return;
    }
    if name != command {
        return;
    }
    let step = at.last().cloned().unwrap_or_default();
    for parameter in needed {
        if given
            .and_then(|given| given.get(parameter.as_str()))
            .is_none()
        {
            errors.push(error(
                format!(
                    "step {step} of {owner} calls `{command}` without `{parameter}`, which has no default, and a section in the command reads it; pass `{parameter}: true` or `false`, or give the parameter a default"
                ),
                &at,
            ));
        }
    }
}

/// Every string in `step`, keys aside.
fn strings(step: &Step) -> Vec<String> {
    fn walk(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(text) => out.push(text.clone()),
            Value::Sequence(items) => items.iter().for_each(|item| walk(item, out)),
            Value::Mapping(map) => map.values().for_each(|item| walk(item, out)),
            Value::Tagged(tagged) => walk(&tagged.value, out),
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Ok(value) = serde_yaml::to_value(step) {
        walk(&value, &mut out);
    }
    out
}

fn path(parts: &[&str]) -> Vec<String> {
    parts.iter().map(ToString::to_string).collect()
}

fn error(message: String, at: &[String]) -> ConfigError {
    ConfigError::new(ErrorCode::InvalidSectionTag, message).at(at)
}
