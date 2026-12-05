//! Renders a job's own steps. A step that names a command is replaced by the command's steps,
//! with its parameters filled in. Any step GitHub Actions can't run is an error that names the
//! job and the step: a step is never dropped.
use crate::context::Context;
use crate::params;
use crate::steps::{convert_run_step, convert_uses_step};
use anyhow::{Context as _, Result, bail};
use cigen::plugin::protocol::{Step, step::StepType};
use serde_yaml::{Mapping, Value};

/// Renders `steps`; `stack` holds the commands being inlined, outermost first.
pub(crate) fn render_steps(
    steps: &[Step],
    context: &Context,
    stack: &mut Vec<String>,
) -> Result<Vec<Mapping>> {
    let mut rendered = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        let label = || format!("step {}", index + 1);
        let Some(step_type) = &step.step_type else {
            bail!("{} is empty", label());
        };
        match step_type {
            StepType::Run(run) => rendered.push(convert_run_step(run).with_context(label)?),
            StepType::Uses(uses) => rendered.push(convert_uses_step(uses).with_context(label)?),
            StepType::RestoreCache(_) | StepType::SaveCache(_) => {
                let kind = if matches!(step_type, StepType::RestoreCache(_)) {
                    "restore_cache"
                } else {
                    "save_cache"
                };
                bail!(
                    "{}: `{kind}` is a CircleCI step. On GitHub, use the `actions/cache` action in a `uses:` step.",
                    label()
                );
            }
            StepType::Custom(custom) => {
                let invocation: Value = serde_yaml::from_str(&custom.yaml)
                    .with_context(|| format!("{}: invalid YAML", label()))?;
                if let Some(step) = github_step_group(&invocation).with_context(label)? {
                    rendered.push(step);
                    continue;
                }
                let (name, given) = parse_invocation(&invocation).with_context(label)?;
                rendered.extend(
                    inline_command(&name, &given, context, stack)
                        .with_context(|| format!("{} (command '{name}')", label()))?,
                );
            }
        }
    }
    Ok(rendered)
}

/// GitHub's own steps that run or wait for other steps: `parallel:` (a group of steps run at
/// once), `wait:`, `wait-all:` and `cancel:` (on `background: true` steps). They pass through as
/// written; their steps are hashed like any other, since a job's hash covers its steps.
pub(crate) const STEP_GROUP_KEYS: &[&str] = &["parallel", "wait", "wait-all", "cancel"];

fn github_step_group(step: &Value) -> Result<Option<Mapping>> {
    let Value::Mapping(mapping) = step else {
        return Ok(None);
    };
    let Some(key) = STEP_GROUP_KEYS
        .iter()
        .find(|key| mapping.contains_key(**key))
    else {
        return Ok(None);
    };
    if *key == "parallel" {
        let steps = mapping.get("parallel").and_then(Value::as_sequence);
        let valid = steps.is_some_and(|steps| {
            !steps.is_empty()
                && steps.iter().all(|step| {
                    step.as_mapping()
                        .is_some_and(|step| step.contains_key("run") || step.contains_key("uses"))
                })
        });
        if !valid {
            bail!(
                "`parallel:` must be a list of steps, each with `run:` or `uses:` (GitHub's step groups)"
            );
        }
    }
    Ok(Some(mapping.clone()))
}

/// `- setup_db` or `- setup_db: { name: test }`.
fn parse_invocation(step: &Value) -> Result<(String, Mapping)> {
    match step {
        Value::String(name) => Ok((name.clone(), Mapping::new())),
        Value::Mapping(mapping) if mapping.len() == 1 => {
            let (key, value) = mapping.iter().next().expect("one entry");
            let name = key.as_str().unwrap_or_default().to_string();
            match value {
                Value::Mapping(given) => Ok((name, given.clone())),
                Value::Null => Ok((name, Mapping::new())),
                _ => bail!("`{name}:` must be followed by a mapping of parameters"),
            }
        }
        _ => {
            let yaml = serde_yaml::to_string(step).unwrap_or_default();
            bail!(
                "the GitHub provider can't render this step:\n{yaml}A step must have `run:` or `uses:`, or name a command defined under `commands:`."
            )
        }
    }
}

fn inline_command(
    name: &str,
    given: &Mapping,
    context: &Context,
    stack: &mut Vec<String>,
) -> Result<Vec<Mapping>> {
    let Some(command) = context.commands.get(name) else {
        bail!(
            "`{name}` is not a step GitHub Actions can run, or a command defined under `commands:`"
        );
    };
    if stack.iter().any(|outer| outer == name) {
        bail!(
            "command '{name}' uses itself ({} → {name})",
            stack.join(" → ")
        );
    }
    let values = params::resolve(name, command, given)?;

    stack.push(name.to_string());
    let steps = render_steps(&command.steps, context, stack);
    stack.pop();

    let mut steps = steps?;
    for step in &mut steps {
        let mut value = Value::Mapping(std::mem::take(step));
        params::substitute(&mut value, &values)?;
        let Value::Mapping(mapping) = value else {
            unreachable!("a mapping stays a mapping")
        };
        *step = mapping;
    }
    Ok(steps)
}
