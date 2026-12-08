//! Strict readers for YAML mappings: wrong types and unknown keys are errors.

use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value as Yaml};
use std::collections::BTreeMap;

pub fn check_keys(map: &Mapping, allowed: &[&str], what: &str) -> Result<()> {
    for key in map.keys() {
        let key = scalar(key)?;
        if !allowed.contains(&key.as_str()) {
            bail!(
                "unknown {what} key `{key}` (mockci knows: {})",
                allowed.join(", ")
            );
        }
    }
    Ok(())
}

pub fn scalar(value: &Yaml) -> Result<String> {
    Ok(match value {
        Yaml::String(s) => s.clone(),
        Yaml::Bool(b) => b.to_string(),
        Yaml::Number(n) => n.to_string(),
        other => bail!("expected a string, found {other:?}"),
    })
}

pub fn optional_scalar(map: &Mapping, key: &str) -> Result<Option<String>> {
    map.get(key)
        .map(|value| scalar(value).with_context(|| format!("in `{key}`")))
        .transpose()
}

pub fn optional_bool(map: &Mapping, key: &str) -> Result<bool> {
    match map.get(key) {
        None => Ok(false),
        Some(Yaml::Bool(b)) => Ok(*b),
        Some(other) => bail!("`{key}` must be true or false, found {other:?}"),
    }
}

/// A mapping of strings (`with`, `env`). GitHub reads a null value (`name:`) as an empty string.
pub fn string_map(map: &Mapping, key: &str) -> Result<BTreeMap<String, String>> {
    match map.get(key) {
        None | Some(Yaml::Null) => Ok(BTreeMap::new()),
        Some(Yaml::Mapping(entries)) => entries
            .iter()
            .map(|(k, v)| {
                let value = match v {
                    Yaml::Null => String::new(),
                    v => scalar(v).with_context(|| format!("in `{key}`"))?,
                };
                Ok((scalar(k)?, value))
            })
            .collect(),
        Some(other) => bail!("`{key}` must be a mapping, found {other:?}"),
    }
}
