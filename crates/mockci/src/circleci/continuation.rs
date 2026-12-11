//! The continuation orb's `continue` and `finish`, run natively: the orb's own script posts to
//! CircleCI's API and writes to the host's `/tmp`.

use super::config::{self, Parameter};
use super::job::{Continued, JobRun, StepResult};
use super::params::resolve;
use crate::yaml::scalar;
use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value as Yaml};
use std::collections::BTreeMap;
use std::collections::BTreeSet;

fn parameter(kind: &str, default: Option<&str>, allowed: &[&str]) -> Parameter {
    Parameter {
        kind: kind.into(),
        default: default.map(|value| Yaml::String(value.into())),
        allowed: allowed.iter().map(|value| value.to_string()).collect(),
    }
}

fn finish_declared() -> BTreeMap<String, Parameter> {
    BTreeMap::from([(
        "circleci_domain".into(),
        parameter("string", Some("circleci.com"), &[]),
    )])
}

fn given(body: &Yaml) -> Result<BTreeMap<String, Yaml>> {
    let map = match body {
        Yaml::Null => Mapping::new(),
        Yaml::Mapping(map) => map.clone(),
        other => bail!("a continuation command takes a mapping, found {other:?}"),
    };
    map.iter()
        .map(|(k, v)| Ok((scalar(k)?, v.clone())))
        .collect()
}

/// The `continue` step's `when` parameter.
pub fn when(body: &Yaml) -> Result<String> {
    Ok(continue_parameters(body)?["when"].clone())
}

pub fn run_continue(job: &mut JobRun, body: &Yaml) -> Result<(String, StepResult)> {
    let parameters = continue_parameters(body)?;
    Ok((
        "Continue Pipeline".into(),
        continue_pipeline(job, &parameters)?,
    ))
}

pub fn run_finish(job: &mut JobRun, body: &Yaml) -> Result<(String, StepResult)> {
    resolve(&finish_declared(), &given(body)?, "continuation/finish")?;
    Ok(("Finish Pipeline".into(), finish(job)))
}

/// The `continue` command's parameters, as orb version 1.0.0 declares them.
fn continue_parameters(body: &Yaml) -> Result<BTreeMap<String, String>> {
    let mut declared = finish_declared();
    declared.insert("configuration_path".into(), parameter("string", None, &[]));
    declared.insert("parameters".into(), parameter("string", Some("{}"), &[]));
    declared.insert(
        "when".into(),
        parameter(
            "enum",
            Some("on_success"),
            &["on_success", "on_fail", "always"],
        ),
    );
    resolve(&declared, &given(body)?, "continuation/continue")
}

const NO_KEY: &str = "CIRCLE_CONTINUATION_KEY is required. Make sure setup workflows are enabled.";

fn take_continuation<'a>(job: &'a mut JobRun) -> Result<&'a mut Option<Continued>, StepResult> {
    let Some(slot) = job.continuation.as_deref_mut() else {
        return Err(StepResult::failed(NO_KEY));
    };
    let slot = &mut slot.continued;
    if slot.is_some() {
        return Err(StepResult::failed(
            "The continue API refused: this pipeline has already been continued",
        ));
    }
    Ok(slot)
}

/// Fails as the orb does, in the orb's order: no continuation key, then unreadable inputs, then
/// whatever the continue API refuses.
fn continue_pipeline(
    job: &mut JobRun,
    parameters: &BTreeMap<String, String>,
) -> Result<StepResult> {
    if job.continuation.is_none() {
        return Ok(StepResult::failed(NO_KEY));
    }
    let dirs = job.dirs();
    let config_path = dirs.resolve(&parameters["configuration_path"], "configuration_path")?;
    let Ok(config) = std::fs::read_to_string(&config_path) else {
        return Ok(StepResult::failed(format!(
            "can't read {}",
            config_path.display()
        )));
    };
    // `parameters` is JSON, or a path to a file holding JSON: the orb tries it as a file first.
    let raw = &parameters["parameters"];
    let text = if raw.trim_start().starts_with('{') {
        raw.clone()
    } else {
        match dirs.resolve(raw, "the parameters file")? {
            file if file.is_file() => std::fs::read_to_string(&file)?,
            _ => raw.clone(),
        }
    };
    let Ok(serde_json::Value::Object(values)) = serde_json::from_str(&text) else {
        return Ok(StepResult::failed("PARAMETERS aren't valid json"));
    };
    let continued =
        config::parse(&config).with_context(|| format!("in {}", config_path.display()))?;
    if continued.setup {
        return Ok(StepResult::failed(
            "The continue API refused: a pipeline can't continue with another setup config",
        ));
    }
    if let Err(error) = resolve(
        &continued.parameters,
        &json_to_yaml(&values)?,
        "the continued config",
    ) {
        return Ok(StepResult::failed(format!(
            "The continue API refused: {error:#}"
        )));
    }
    // CircleCI's rule (its dynamic config docs): a parameter the trigger set to a value other
    // than the setup config's default, passed again, fails the continue request.
    if let Some(slot) = job.continuation.as_deref()
        && values.keys().any(|name| slot.set_by_trigger.contains(name))
    {
        return Ok(StepResult::failed(
            "{\"message\":\"Conflicting pipeline parameters.\"}",
        ));
    }
    let slot = match take_continuation(job) {
        Ok(slot) => slot,
        Err(result) => return Ok(result),
    };
    *slot = Some(Continued {
        config: Some(config),
        parameters: values.clone(),
    });
    Ok(StepResult::ok(format!(
        "continued with {} and parameters {}",
        parameters["configuration_path"],
        serde_json::Value::Object(values)
    )))
}

fn finish(job: &mut JobRun) -> StepResult {
    match take_continuation(job) {
        Ok(slot) => {
            *slot = Some(Continued {
                config: None,
                parameters: serde_json::Map::new(),
            });
            StepResult::ok("finished the pipeline without continuing")
        }
        Err(result) => result,
    }
}

/// Pipeline parameter values as JSON (from the trigger or a continuation), as YAML.
pub fn json_to_yaml(
    values: &serde_json::Map<String, serde_json::Value>,
) -> Result<BTreeMap<String, Yaml>> {
    values
        .iter()
        .map(|(name, value)| {
            let value = match value {
                serde_json::Value::Bool(b) => Yaml::Bool(*b),
                serde_json::Value::String(s) => Yaml::String(s.clone()),
                serde_json::Value::Number(n) => serde_yaml::to_value(n)?,
                other => bail!(
                    "pipeline parameter `{name}` must be a string, number or boolean, got {other}"
                ),
            };
            Ok((name.clone(), value))
        })
        .collect()
}

/// The pipeline parameters the trigger set to a value other than the setup config's default.
pub fn set_by_trigger(
    setup: &config::Config,
    given: &serde_json::Map<String, serde_json::Value>,
) -> Result<BTreeSet<String>> {
    Ok(json_to_yaml(given)?
        .into_iter()
        .filter(|(name, value)| {
            setup
                .parameters
                .get(name)
                .is_none_or(|declared| declared.default.as_ref() != Some(value))
        })
        .map(|(name, _)| name)
        .collect())
}

/// The continued pipeline's parameters: the trigger's, which CircleCI passes on itself (those
/// the continued config declares), then those the continue request passed.
pub fn carried_over(
    continued: &config::Config,
    given: &serde_json::Map<String, serde_json::Value>,
    passed: serde_json::Map<String, serde_json::Value>,
) -> serde_json::Map<String, serde_json::Value> {
    let mut parameters: serde_json::Map<_, _> = given
        .iter()
        .filter(|(name, _)| continued.parameters.contains_key(*name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    parameters.extend(passed);
    parameters
}
