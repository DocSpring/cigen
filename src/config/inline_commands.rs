//! A command whose steps hold `- modules:` (#436) is put into each job that uses it, its
//! parameters filled in, before the job's modules are placed: the modules a job lists differ from
//! job to job, so such a command can't be one shared CircleCI command. Every other command stays
//! as it was written, rendered by its provider. Commands are filled as the GitHub provider fills
//! them (`<< parameters.x >>`, a whole-value template keeping its type), with CircleCI's rules
//! (its `\<<` escape kept for the provider) when the config generates for CircleCI. Each call is
//! checked first: a parameter the command doesn't declare, a required one not given, or a value
//! its type doesn't allow fails naming the command and the job before anything is put in. A call
//! inlining can't put in (nested in another step, or not `- name` / `- name: {…}`) is refused,
//! since the command is no longer defined for it to call.

mod nested;
mod resolve;

use super::{ConfigError, ErrorCode};
use crate::schema::{CigenConfig, CommandDefinition, Step};
use crate::templates::{self, Rules};
use resolve::{resolve, shown};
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
        if let Some(called) = nested::called(&command.steps, &placing) {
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
    let commands: BTreeMap<String, CommandDefinition> = placing
        .iter()
        .filter_map(|name| {
            config
                .commands
                .remove(name)
                .map(|command| (name.clone(), command))
        })
        .collect();
    let circleci = config
        .providers
        .iter()
        .any(|provider| provider == "circleci");
    let rules = if circleci {
        Rules::CircleCi
    } else {
        Rules::GitHub
    };
    for (job_id, job) in &mut config.jobs {
        let workflow = job.workflow.clone().unwrap_or_default();
        let lists_modules = !job.modules.is_empty();
        let mut steps = Vec::with_capacity(job.steps.len());
        // Where each step came from: the job's step, and the command that put it in, if one did.
        let mut sources = Vec::with_capacity(job.steps.len());
        let matrix = job.matrix.clone();
        let github = job.github.clone();
        for (index, step) in std::mem::take(&mut job.steps).into_iter().enumerate() {
            let Some((name, given)) = call(&step).filter(|(name, _)| commands.contains_key(name))
            else {
                if let Some(called) = nested::called(std::slice::from_ref(&step), &placing) {
                    errors.push(left_in(job_id, called, &workflow, index));
                }
                steps.push(step);
                sources.push((index, None));
                continue;
            };
            let call_index = index;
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
            let filling = Filling {
                circleci,
                rules,
                matrix: matrix.as_ref(),
                github: github.as_ref(),
            };
            match expand(&name, &commands[&name], &given, &filling) {
                Ok(inlined) => {
                    for step in inlined {
                        steps.push(step);
                        sources.push((call_index, Some(name.clone())));
                    }
                }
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
        if sources.iter().any(|(_, command)| command.is_some()) {
            job.step_sources = sources;
        }
    }
    errors
}

/// A call of a command with `- modules:` that isn't one of the job's own steps written
/// `- name` or `- name: { … }`.
fn left_in(job_id: &str, called: &str, workflow: &str, index: usize) -> ConfigError {
    let index = index.to_string();
    ConfigError::new(
        ErrorCode::ModulePlacement,
        format!(
            "job `{job_id}` uses command `{called}`, which has a `- modules:` step, in a form cigen \
             can't put into the job: nested in another step, or with a value that isn't a mapping"
        ),
    )
    .at(&["workflows", workflow, "jobs", job_id, "steps", index.as_str()])
    .suggest(format!(
        "Call `{called}` as one of the job's own steps, `- {called}` or `- {called}: {{ parameter: value }}`."
    ))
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
/// How a call's values are checked and filled: for CircleCI or GitHub, and the job's matrix.
struct Filling<'a> {
    circleci: bool,
    rules: Rules,
    matrix: Option<&'a crate::schema::JobMatrix>,
    github: Option<&'a Mapping>,
}

fn expand(
    name: &str,
    command: &CommandDefinition,
    given: &Mapping,
    filling: &Filling,
) -> Result<Vec<Step>, String> {
    let values = resolve(
        command,
        given,
        filling.circleci,
        filling.matrix,
        filling.github,
    )?;
    let rules = filling.rules;
    command
        .steps
        .iter()
        .map(|step| {
            if is_marker(step) {
                return Ok(step.clone());
            }
            let mut value = serde_yaml::to_value(step).map_err(|error| error.to_string())?;
            substitute(&mut value, &values, rules)?;
            serde_yaml::from_value(value).map_err(|error| {
                format!("a step of command `{name}` can't be read once filled in: {error}")
            })
        })
        .collect()
}

/// `value` with each `<< parameters.x >>` filled in. A string that's only a template takes the
/// value itself, so `true` stays a boolean. Other templates (`<< pipeline.x >>`) stay for the
/// provider, and a parameter the command doesn't declare is an error. CircleCI's `\<<` escape
/// is kept, for the provider to render as CircleCI does.
fn substitute(
    value: &mut Value,
    values: &BTreeMap<String, Value>,
    rules: Rules,
) -> Result<(), String> {
    match value {
        Value::String(text) => {
            if let Some(whole) = whole_parameter(text).and_then(|name| values.get(name)) {
                *value = whole.clone();
                return Ok(());
            }
            // `fill` drops an escape's backslash; the provider needs it, so it's put back.
            const KEPT: &str = "\u{0}cigen-escaped\u{0}";
            let kept = match rules {
                Rules::CircleCi => text.replace("\\<<", KEPT),
                Rules::GitHub => text.clone(),
            };
            // CircleCI's section tags (#812), rendered with the call's booleans first: in the
            // job, a tag left in would read the job's own parameter.
            let kept = match rules {
                Rules::CircleCi => templates::sections::render(&kept, |name| {
                    values.get(name).and_then(Value::as_bool)
                })?,
                Rules::GitHub => kept,
            };
            let filled = templates::fill(&kept, rules, |inner| {
                match inner.strip_prefix("parameters.") {
                    Some(name) => values
                        .get(name)
                        .map(shown)
                        .ok_or_else(|| format!("`<< {inner} >>` isn't one of its parameters")),
                    None => Ok(format!("<< {inner} >>")),
                }
            })?;
            *text = filled.replace(KEPT, "\\<<");
            // Values put next to the command's text can make a tag neither held alone
            // (`<` before `< parameters.secret >>`): CircleCI would read the job's own.
            if rules == Rules::CircleCi
                && let Some(inner) = templates::named(text, Rules::CircleCi)
                    .into_iter()
                    .find(|inner| inner.starts_with("parameters."))
            {
                return Err(format!(
                    "filled in, its step text `{text}` holds `<< {inner} >>`, which would read the \
                     job's own parameter: a value and the text around it make the tag"
                ));
            }
        }
        Value::Sequence(items) => {
            for item in items {
                substitute(item, values, rules)?;
            }
        }
        Value::Mapping(mapping) => {
            for (_, item) in mapping.iter_mut() {
                substitute(item, values, rules)?;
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
