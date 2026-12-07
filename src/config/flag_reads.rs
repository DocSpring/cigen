//! `${{ flags.<name> }}` in a job or a command: a variant flag's value. On CircleCI it becomes
//! the pipeline parameter `<< pipeline.parameters.cigen_flag_<name> >>`, which the setup job sets
//! to one of the flag's `values` when it continues the pipeline (never to text from the commit).
//! A job reading it then hashes the value like any pipeline value, so a pass with one value never
//! skips a run with the other, and a job that doesn't read it is unchanged.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::FlagConfig;
use serde_yaml::Value;
use std::collections::BTreeMap;

/// The pipeline parameter a variant flag's value is in.
pub fn parameter(name: &str) -> String {
    format!("cigen_flag_{name}")
}

/// Replaces every `${{ flags.<name> }}` in `value`'s strings, where `at` is its place in the
/// config. A name that isn't a variant flag is an error; other expressions are left as written.
pub(super) fn substitute(
    value: &mut Value,
    flags: &BTreeMap<String, FlagConfig>,
    at: &[&str],
) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    walk(value, &mut |text| match replace(text, flags) {
        Ok(Some(replaced)) => *text = replaced,
        Ok(None) => {}
        Err(error) => errors.push(error.at(at)),
    });
    errors
}

fn walk(value: &mut Value, visit: &mut dyn FnMut(&mut String)) {
    match value {
        Value::String(text) => visit(text),
        Value::Sequence(items) => items.iter_mut().for_each(|item| walk(item, visit)),
        Value::Mapping(map) => map.values_mut().for_each(|inner| walk(inner, visit)),
        Value::Tagged(tagged) => walk(&mut tagged.value, visit),
        _ => {}
    }
}

/// `text` with its flag reads replaced, or `None` when it has none.
fn replace(
    text: &str,
    flags: &BTreeMap<String, FlagConfig>,
) -> Result<Option<String>, ConfigError> {
    if !text.contains("${{") {
        return Ok(None);
    }
    let mut out = String::new();
    let mut rest = text;
    let mut changed = false;
    while let Some(start) = rest.find("${{") {
        let Some(len) = rest[start..].find("}}") else {
            break;
        };
        let expression = &rest[start + 3..start + len];
        let inner = expression.trim();
        out.push_str(&rest[..start]);
        match inner.strip_prefix("flags.") {
            Some(name) => {
                check(name, flags)?;
                out.push_str(&format!("<< pipeline.parameters.{} >>", parameter(name)));
                changed = true;
            }
            None if inner == "flags" || inner.starts_with("flags[") => {
                return Err(ConfigError::new(
                    ErrorCode::InvalidFlag,
                    format!("`${{{{ {inner} }}}}` doesn't name one flag"),
                )
                .suggest("Read a variant flag's value as `${{ flags.<name> }}`."));
            }
            None => out.push_str(&rest[start..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    Ok(changed.then_some(out))
}

fn check(name: &str, flags: &BTreeMap<String, FlagConfig>) -> Result<(), ConfigError> {
    match flags.get(name) {
        Some(flag) if !flag.values.is_empty() => Ok(()),
        Some(_) => Err(ConfigError::new(
            ErrorCode::InvalidFlag,
            format!("`${{{{ flags.{name} }}}}` reads flag `{name}`, which has no `values`"),
        )
        .suggest(format!(
            "Give `{name}` two `values` and a `default` to read it, or gate the job with `run_if_flag: {name}`."
        ))),
        None => {
            let variants: Vec<&str> = flags
                .iter()
                .filter(|(_, flag)| !flag.values.is_empty())
                .map(|(name, _)| name.as_str())
                .collect();
            Err(ConfigError::new(
                ErrorCode::InvalidFlag,
                format!("`${{{{ flags.{name} }}}}` reads flag `{name}`, which `flags` doesn't define"),
            )
            .suggest(if variants.is_empty() {
                "Define it under the top-level `flags:` with `values` and a `default`.".to_string()
            } else {
                format!("Variant flags: {}.", variants.join(", "))
            }))
        }
    }
}
