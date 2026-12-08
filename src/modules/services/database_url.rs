//! The `database_url` parameter: the variable the one database's URL goes in, or `false` for
//! none. A name must be one the module and the CI system don't already set, and naming one when
//! the job doesn't have exactly one database is an error, since no URL would go in it.

use super::Configured;
use super::kinds::KINDS;
use anyhow::{Result, bail};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// Variables CI systems set themselves, or that a shell needs.
const RESERVED: &[&str] = &["PATH", "HOME", "SHELL", "USER", "PWD", "TMPDIR", "CI"];
const RESERVED_PREFIXES: &[&str] = &["GITHUB_", "RUNNER_", "CIRCLE_", "ACTIONS_"];

/// The variable `database_url` names for `services`: `DATABASE_URL` when it's left out, none
/// for `false`.
pub(super) fn database_url(
    value: Option<&Value>,
    services: &[Configured],
) -> Result<Option<String>> {
    let name = match value {
        None => return Ok(Some("DATABASE_URL".to_string())),
        Some(Value::Bool(false)) => return Ok(None),
        Some(Value::String(name)) if is_variable_name(name) => name.clone(),
        Some(other) => bail!(
            "must be an environment variable name (`DATABASE_URL`, `TEST_DATABASE_URL`) or `false` for none, not `{}`",
            serde_json::to_string(other).unwrap_or_default()
        ),
    };
    if exported_names().contains(&name) {
        bail!(
            "`{name}` is a variable the module sets itself; name another, such as `TEST_DATABASE_URL`"
        );
    }
    if RESERVED.contains(&name.as_str()) || RESERVED_PREFIXES.iter().any(|p| name.starts_with(p)) {
        bail!(
            "`{name}` is a variable the CI system or the shell sets; name another, such as `TEST_DATABASE_URL`"
        );
    }
    let databases: Vec<&str> = services
        .iter()
        .filter(|service| service.kind.database && service.variables)
        .map(|service| service.kind.name)
        .collect();
    if databases.len() != 1 {
        let why = if databases.is_empty() {
            "the job has no database (`postgres` or `mysql`) that sets its variables".to_string()
        } else {
            format!(
                "the job has {} databases ({}), so cigen can't tell which URL to set",
                databases.len(),
                databases.join(", ")
            )
        };
        bail!(
            "`{name}` would hold the one database's URL, but {why}; remove `database_url`, or set it to `false`"
        );
    }
    Ok(Some(name))
}

fn is_variable_name(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Every variable the module's services export, besides `DATABASE_URL`.
pub(super) fn exported_names() -> Vec<String> {
    let mut names = Vec::new();
    for kind in KINDS {
        let env: BTreeMap<String, String> = kind
            .defaults
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        let vars = kind
            .exports(&env, "host", "1", &str::to_string)
            .expect("a service's defaults give its exports");
        for (key, _) in vars {
            if key != "DATABASE_URL" {
                names.push(key);
            }
        }
    }
    names
}
