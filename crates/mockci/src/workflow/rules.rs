//! What the parser accepts: the keys GitHub allows at each level, and runner labels.

use anyhow::{Result, bail};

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
