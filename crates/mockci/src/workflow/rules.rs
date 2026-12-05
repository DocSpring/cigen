//! What the parser accepts: the keys GitHub allows at each level, runner labels, and
//! `timeout-minutes`.

use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value as Yaml};

pub(super) const WORKFLOW_KEYS: &[&str] = &[
    "name",
    "run-name",
    "on",
    "env",
    "jobs",
    "permissions",
    "concurrency",
    "defaults",
];
pub(super) const JOB_KEYS: &[&str] = &[
    "name",
    "runs-on",
    "needs",
    "if",
    "env",
    "steps",
    "outputs",
    "container",
    "services",
    "strategy",
    "permissions",
    "concurrency",
    "timeout-minutes",
    "continue-on-error",
    "defaults",
    "environment",
];
pub(super) const STEP_KEYS: &[&str] = &[
    "id",
    "name",
    "uses",
    "run",
    "with",
    "env",
    "if",
    "shell",
    "continue-on-error",
    "working-directory",
    "timeout-minutes",
    "background",
];

/// GitHub-hosted, larger and third-party runner labels never contain `:` or `/`; a value
/// that does is a container image put in the wrong place.
pub(super) fn check_runner_label(label: &str) -> Result<()> {
    if label.starts_with("${{") {
        return Ok(());
    }
    if label.contains(':') || label.contains('/') {
        bail!("`runs-on: {label}` looks like a container image, not a runner label");
    }
    Ok(())
}

/// `timeout-minutes` as written: a positive number of minutes, or an expression (which
/// mockci doesn't evaluate; `Simulator::time_out_during` refuses to rely on one).
pub(super) fn timeout_minutes(map: &Mapping) -> Result<Option<String>> {
    let Some(value) = map.get("timeout-minutes") else {
        return Ok(None);
    };
    let text = match value {
        Yaml::Number(number) => number.to_string(),
        Yaml::String(text) => text.clone(),
        other => bail!("`timeout-minutes` must be a number of minutes, found {other:?}"),
    };
    if text.trim_start().starts_with("${{") {
        return Ok(Some(text));
    }
    let minutes: f64 = text
        .trim()
        .parse()
        .ok()
        .with_context(|| format!("`timeout-minutes: {text}` isn't a number of minutes"))?;
    if !(minutes > 0.0 && minutes.is_finite()) {
        bail!("`timeout-minutes: {text}` must be more than 0");
    }
    Ok(Some(text))
}
