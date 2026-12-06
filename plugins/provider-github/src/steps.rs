//! Converts a job's own steps to GitHub steps.
use anyhow::{Result, bail};
use cigen::plugin::protocol::{JobDefinition, RunStep, UsesStep};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

use crate::yaml::{map_from_string_map, parse_yaml_value};

pub(crate) fn convert_run_step(run: &RunStep) -> Result<Mapping> {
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
    insert_extra_keys(&mut mapping, &run.extra, RUN_STEP_KEYS)?;
    Ok(mapping)
}

pub(crate) fn convert_uses_step(uses: &UsesStep) -> Result<Mapping> {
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
    insert_extra_keys(&mut mapping, &uses.extra, USES_STEP_KEYS)?;
    Ok(mapping)
}

/// GitHub step keys cigen doesn't model, which it passes through untouched.
const RUN_STEP_KEYS: &[&str] = &[
    "background",
    "continue-on-error",
    "id",
    "shell",
    "timeout-minutes",
    "working-directory",
];
const USES_STEP_KEYS: &[&str] = &[
    "background",
    "continue-on-error",
    "env",
    "id",
    "timeout-minutes",
];

/// Copies a step's other keys into it, failing on any key a GitHub step of that kind can't have.
fn insert_extra_keys(
    mapping: &mut Mapping,
    extra: &BTreeMap<String, String>,
    allowed: &[&str],
) -> Result<()> {
    for (key, value) in extra {
        if !allowed.contains(&key.as_str()) {
            let hint = match key.as_str() {
                "working_directory" => " Write `working-directory`.".to_string(),
                "environment" => " Write `env`.".to_string(),
                _ => format!(" A GitHub step here can have: {}.", allowed.join(", ")),
            };
            bail!("`{key}` is not a GitHub step key.{hint}");
        }
        mapping.insert(Value::String(key.clone()), parse_yaml_value(value));
    }
    Ok(())
}

/// [`apply_condition`] for a job's own step, which may be one of GitHub's step groups: a
/// `parallel:` group's steps each get the condition, and `wait`, `wait-all` and `cancel` steps,
/// which GitHub always runs and which take no `if:`, get none (they wait on or cancel steps the
/// condition already skipped).
pub(crate) fn apply_step_condition(step: &mut Mapping, condition: &str) {
    if let Some(Value::Sequence(group)) = step.get_mut("parallel") {
        for inner in group {
            if let Value::Mapping(inner) = inner {
                apply_condition(inner, condition);
            }
        }
    } else if !["wait", "wait-all", "cancel"]
        .iter()
        .any(|key| step.contains_key(*key))
    {
        apply_condition(step, condition);
    }
}

/// Fails when `job`'s own `if:` has text outside its `${{ }}` (`github_expr::check_condition`):
/// GitHub would run it always, and cigen's plan or skip combined with it would be lost.
pub(crate) fn check_job_condition(job: &JobDefinition) -> anyhow::Result<()> {
    let Some(yaml) = job.extra.get("if") else {
        return Ok(());
    };
    if let Ok(Value::String(condition)) = serde_yaml::from_str::<Value>(yaml) {
        cigen::github_expr::check_condition(&condition)
            .map_err(|error| anyhow::anyhow!("job '{}': {error}", job.id))?;
    }
    Ok(())
}

/// ANDs `condition` into the step's `if:`. A render refused an `if:` with text outside its
/// `${{ }}` (`github_expr::check_condition`), so the step's is one whole expression or none.
pub(crate) fn apply_condition(step: &mut Mapping, condition: &str) {
    let key = Value::String("if".into());
    if let Some(existing) = step.get(&key).and_then(Value::as_str) {
        // Strip ${{ }} from existing condition if present
        let existing_expr = cigen::github_expr::whole_expression(existing).unwrap_or(existing);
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

pub(crate) fn is_node_action(module: &str) -> bool {
    module.starts_with("actions/cache@")
        || module.starts_with("actions/cache/")
        || module.starts_with("actions/download-artifact@")
        || module.starts_with("actions/upload-artifact@")
        || module.starts_with("actions/github-script@")
        || module.starts_with("actions/configure-pages@")
        || module.starts_with("actions/deploy-pages@")
        || module.starts_with("actions/setup-node@")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extra(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn uses_steps_keep_their_name_and_github_keys() {
        let uses = UsesStep {
            name: "Setup Node.js".into(),
            module: "actions/setup-node@v4".into(),
            extra: extra(&[("id", "node"), ("continue-on-error", "true")]),
            ..Default::default()
        };
        let rendered = serde_yaml::to_string(&convert_uses_step(&uses).unwrap()).unwrap();
        assert_eq!(
            rendered,
            "name: Setup Node.js\nuses: actions/setup-node@v4\ncontinue-on-error: true\nid: node\n"
        );
    }

    #[test]
    fn run_steps_keep_their_github_keys() {
        let run = RunStep {
            command: "make".into(),
            extra: extra(&[("shell", "bash"), ("working-directory", "app")]),
            ..Default::default()
        };
        let rendered = serde_yaml::to_string(&convert_run_step(&run).unwrap()).unwrap();
        assert_eq!(rendered, "run: make\nshell: bash\nworking-directory: app\n");
    }

    #[test]
    fn keys_a_github_step_cannot_have_are_errors() {
        let run = RunStep {
            command: "make".into(),
            extra: extra(&[("working_directory", "app")]),
            ..Default::default()
        };
        let error = convert_run_step(&run).unwrap_err().to_string();
        assert!(error.contains("Write `working-directory`"), "{error}");

        let uses = UsesStep {
            module: "actions/checkout@v4".into(),
            extra: extra(&[("shell", "bash")]),
            ..Default::default()
        };
        let error = convert_uses_step(&uses).unwrap_err().to_string();
        assert!(
            error.contains("`shell` is not a GitHub step key"),
            "{error}"
        );
    }

    #[test]
    fn only_a_whole_expression_loses_its_braces_when_combined() {
        let mut step = Mapping::new();
        step.insert(
            Value::String("if".into()),
            Value::String("${{ format('}}', a) == 'x' }}".into()),
        );
        apply_condition(&mut step, "c");
        assert_eq!(
            step.get("if").and_then(Value::as_str),
            Some("(format('}}', a) == 'x') && (c)")
        );
    }
}
