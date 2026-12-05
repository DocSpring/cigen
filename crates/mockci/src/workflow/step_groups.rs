//! GitHub's steps that start, wait for or stop other steps: `background:` on a run or uses step,
//! and the `wait:`, `wait-all:`, `cancel:` and `parallel:` steps. A step group runs nothing of
//! its own and always runs: GitHub refuses `if:` on one.

use super::{Step, parse_step};
use crate::yaml::{check_keys, optional_bool, optional_scalar, scalar};
use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value as Yaml};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub enum StepGroup {
    /// `wait:`: waits for the background steps with these ids.
    Wait(Vec<String>),
    /// `wait-all:`: waits for every background step still running.
    WaitAll,
    /// `cancel:`: stops the background step with this id.
    Cancel(String),
    /// `parallel:`: these steps run as background steps, then a `wait` for all of them.
    Parallel(Vec<Step>),
}

impl StepGroup {
    pub fn display_name(&self) -> String {
        match self {
            StepGroup::Wait(ids) => format!("Wait for {}", ids.join(", ")),
            StepGroup::WaitAll => "Wait for all background steps".into(),
            StepGroup::Cancel(id) => format!("Cancel {id}"),
            StepGroup::Parallel(steps) => format!("Run {} steps in parallel", steps.len()),
        }
    }
}

const GROUP_KEYS: &[&str] = &["parallel", "wait", "wait-all", "cancel"];
const ALLOWED: &[&str] = &[
    "name",
    "id",
    "continue-on-error",
    "parallel",
    "wait",
    "wait-all",
    "cancel",
];

/// The step `map` describes, if it's a step group.
pub(super) fn parse(index: usize, map: &Mapping) -> Result<Option<Step>> {
    let present: Vec<&str> = GROUP_KEYS
        .iter()
        .copied()
        .filter(|key| map.contains_key(*key))
        .collect();
    let key = match present.as_slice() {
        [] => return Ok(None),
        [key] => *key,
        _ => bail!(
            "a step can have only one of `parallel`, `wait`, `wait-all` and `cancel`, found {}",
            present.join(", ")
        ),
    };
    if map.contains_key("if") {
        bail!("a `{key}` step can't have `if:`: GitHub always runs it");
    }
    check_keys(map, ALLOWED, &format!("`{key}` step"))?;
    let value = &map[key];
    let group = match key {
        "wait" => StepGroup::Wait(match value {
            Yaml::Sequence(ids) if ids.is_empty() => bail!("`wait:` needs at least one step id"),
            Yaml::Sequence(ids) => ids.iter().map(scalar).collect::<Result<_>>()?,
            other => vec![scalar(other).context("`wait:` takes a step id, or a list of them")?],
        }),
        "wait-all" => {
            if !value.is_null() {
                bail!("`wait-all:` takes no arguments");
            }
            StepGroup::WaitAll
        }
        "cancel" => StepGroup::Cancel(scalar(value).context("`cancel:` takes one step id")?),
        _ => {
            let Yaml::Sequence(steps) = value else {
                bail!("`parallel:` must be a list of steps");
            };
            if steps.is_empty() {
                bail!("`parallel:` needs at least one step");
            }
            let steps = steps
                .iter()
                .enumerate()
                .map(|(position, inner)| {
                    let step = parse_step(index, inner)
                        .with_context(|| format!("in step {} of `parallel:`", position + 1))?;
                    if step.group.is_some() {
                        bail!(
                            "step {} of `parallel:` is a step group, which can't be inside one",
                            position + 1
                        );
                    }
                    Ok(step)
                })
                .collect::<Result<_>>()?;
            StepGroup::Parallel(steps)
        }
    };
    Ok(Some(Step {
        index,
        id: optional_scalar(map, "id")?,
        name: optional_scalar(map, "name")?,
        uses: None,
        run: None,
        with: BTreeMap::new(),
        env: BTreeMap::new(),
        condition: None,
        shell: None,
        working_directory: None,
        continue_on_error: optional_bool(map, "continue-on-error")?,
        timeout_minutes: None,
        background: None,
        group: Some(group),
    }))
}

/// A run or uses step's `background:`, as written.
pub(super) fn background(map: &Mapping) -> Result<Option<String>> {
    match map.get("background") {
        None => Ok(None),
        Some(Yaml::Bool(value)) => Ok(Some(value.to_string())),
        // A quoted `'true'` or `'false'`, as the runner reads an input it gets as text.
        Some(Yaml::String(text)) if matches!(text.trim(), "true" | "false") => {
            Ok(Some(text.trim().to_string()))
        }
        Some(Yaml::String(text)) if text.trim_start().starts_with("${{") => {
            crate::expr::check_interpolation(text)?;
            Ok(Some(text.clone()))
        }
        Some(other) => bail!("`background` must be true, false or an expression, found {other:?}"),
    }
}
