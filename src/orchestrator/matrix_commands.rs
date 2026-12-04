//! A command a cigen `matrix:` job runs is shared by every instance, so it can't hold one
//! instance's values. When a command's steps read the matrix, each instance gets the command's
//! steps in place of the reference, and they're given its values like the job's own steps
//! (#105). A command with parameters can't be inlined that way (its `<< parameters.x >>` would
//! reach the job unfilled), so a command that declares parameters and reads the matrix, in its
//! steps or a parameter's default, is an error.

use super::matrix::Place;
use super::matrix_expr::{expression_bodies, outside_expressions, reads_matrix};
use crate::schema::{CommandDefinition, Job, Step};
use anyhow::{Result, bail};
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};

/// `job` with every command reference whose steps read the matrix replaced by those steps.
pub fn inline(job: &Job, commands: &BTreeMap<String, CommandDefinition>) -> Result<Job> {
    let mut inlined = job.clone();
    inlined.steps = expand(&job.steps, commands, &mut Vec::new())?;
    Ok(inlined)
}

fn expand(
    steps: &[Step],
    commands: &BTreeMap<String, CommandDefinition>,
    stack: &mut Vec<String>,
) -> Result<Vec<Step>> {
    let mut expanded = Vec::with_capacity(steps.len());
    for step in steps {
        match command_reference(step, commands) {
            Some((name, _))
                if reads(name, commands, &mut BTreeSet::new())
                    && !commands[name].parameters.is_empty() =>
            {
                bail!(
                    "command `{name}` declares parameters and reads the matrix, so cigen can't give it each instance's values; have the job pass the value in (`- {name}: {{ target: '${{{{ matrix.target }}}}' }}`) and read `<< parameters.target >>` in the command instead of `matrix`"
                )
            }
            Some((name, false)) if reads(name, commands, &mut BTreeSet::new()) => {
                if stack.iter().any(|seen| seen == name) {
                    bail!("command `{name}` runs itself");
                }
                stack.push(name.to_string());
                expanded.extend(expand(&commands[name].steps, commands, stack)?);
                stack.pop();
            }
            Some((name, true)) if reads(name, commands, &mut BTreeSet::new()) => bail!(
                "command `{name}` reads the matrix, and this matrix job calls it with parameters, so cigen can't give it each instance's values; have the job pass the value as a parameter and read `<< parameters.<name> >>` in the command instead of `matrix`"
            ),
            _ => expanded.push(step.clone()),
        }
    }
    Ok(expanded)
}

/// The command a step runs, and whether it passes parameters: `- name` or `- name: {…}`.
fn command_reference<'a>(
    step: &'a Step,
    commands: &BTreeMap<String, CommandDefinition>,
) -> Option<(&'a str, bool)> {
    let Step::Custom(value) = step else {
        return None;
    };
    match value {
        Value::String(name) if commands.contains_key(name) => Some((name, false)),
        Value::Mapping(map) if map.len() == 1 => {
            let (key, _) = map.iter().next()?;
            let name = key.as_str()?;
            commands.contains_key(name).then_some((name, true))
        }
        _ => None,
    }
}

/// Whether command `name`'s steps or parameter defaults, or a command they run, read the matrix.
fn reads(
    name: &str,
    commands: &BTreeMap<String, CommandDefinition>,
    seen: &mut BTreeSet<String>,
) -> bool {
    if !seen.insert(name.to_string()) {
        return false;
    }
    let command = &commands[name];
    let defaults = command
        .parameters
        .values()
        .filter_map(|parameter| parameter.default.as_ref())
        .any(|default| value_reads(default, Place::Other));
    defaults
        || command.steps.iter().any(|step| {
            let nested = command_reference(step, commands)
                .is_some_and(|(nested, _)| reads(nested, commands, seen));
            nested || serde_yaml::to_value(step).is_ok_and(|value| value_reads(&value, Place::Step))
        })
}

fn value_reads(value: &Value, place: Place) -> bool {
    match value {
        Value::String(text) => text_reads(text, place == Place::Condition),
        Value::Sequence(items) => items.iter().any(|item| value_reads(item, place.item())),
        Value::Mapping(map) => map
            .iter()
            .any(|(key, item)| value_reads(item, place.key(key))),
        Value::Tagged(tagged) => value_reads(&tagged.value, place),
        _ => false,
    }
}

/// Whether text reads the matrix: in a `${{ }}`, or outside one in a condition.
fn text_reads(text: &str, condition: bool) -> bool {
    if condition && reads_matrix(&outside_expressions(text)) {
        return true;
    }
    expression_bodies(text).into_iter().any(reads_matrix)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commands(yaml: &str) -> BTreeMap<String, CommandDefinition> {
        serde_yaml::from_str(yaml).unwrap()
    }

    fn job(yaml: &str) -> Job {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn a_command_that_reads_the_matrix_is_inlined_and_others_kept() {
        let commands = commands(concat!(
            "cross: { steps: [ { run: 'cross test', if: \"matrix.target != ''\" } ] }\n",
            "outer: { steps: [ cross ] }\n",
            "plain: { steps: [ { run: make } ] }\n",
        ));
        let job = job("matrix: { target: [a] }\nsteps: [ outer, plain ]\n");
        let inlined = inline(&job, &commands).unwrap();
        let steps = serde_json::to_string(&inlined.steps).unwrap();
        assert!(steps.contains("cross test"), "{steps}");
        assert!(!steps.contains("\"outer\""), "{steps}");
        assert!(steps.contains("\"plain\""), "{steps}");
    }

    #[test]
    fn a_command_that_declares_parameters_and_reads_the_matrix_is_an_error() {
        // Called bare, its `<< parameters.flags >>` would reach the job unfilled.
        for command in [
            "build: { parameters: { flags: { type: string, default: --release } }, steps: [ { run: 'cargo build << parameters.flags >> --target ${{ matrix.target }}' } ] }\n",
            "build: { parameters: { target: { type: string, default: '${{ matrix.target }}' } }, steps: [ { run: 'cargo build --target << parameters.target >>' } ] }\n",
        ] {
            let job = job("matrix: { target: [a] }\nsteps: [ build ]\n");
            let error = inline(&job, &commands(command)).unwrap_err().to_string();
            assert!(
                error.contains("declares parameters and reads the matrix"),
                "{error}"
            );
        }
    }

    #[test]
    fn a_command_with_parameters_that_reads_the_matrix_is_an_error() {
        let commands = commands(
            "cross: { parameters: { x: { type: string } }, steps: [ { run: 'echo ${{ matrix.target }}' } ] }\n",
        );
        let job = job("matrix: { target: [a] }\nsteps: [ { cross: { x: y } } ]\n");
        let error = inline(&job, &commands).unwrap_err().to_string();
        assert!(
            error.contains("can't give it each instance's values"),
            "{error}"
        );
    }
}
