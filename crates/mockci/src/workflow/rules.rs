//! What the parser accepts: the keys GitHub allows at each level, runner labels, and
//! `timeout-minutes`.

use crate::yaml::{check_keys, optional_bool, optional_scalar, scalar};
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

/// A job's `runs-on`: one label, or the list of labels a self-hosted runner must all have.
pub(super) fn runner_labels(value: &Yaml) -> Result<Vec<String>> {
    let labels = match value {
        Yaml::Sequence(labels) => labels
            .iter()
            .map(|label| scalar(label).context("in `runs-on`"))
            .collect::<Result<Vec<_>>>()?,
        label => vec![scalar(label).context("in `runs-on`")?],
    };
    if labels.is_empty() {
        bail!("`runs-on` names no runner label");
    }
    for label in &labels {
        check_runner_label(label)?;
    }
    Ok(labels)
}

/// GitHub-hosted, larger and third-party runner labels never contain `:` or `/`; a value
/// that does is a container image put in the wrong place.
fn check_runner_label(label: &str) -> Result<()> {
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

/// `defaults.run` of a workflow or job mapping.
#[derive(Default)]
pub(super) struct RunDefaults {
    pub(super) shell: Option<String>,
    pub(super) working_directory: Option<String>,
}

/// GitHub allows only these under `defaults.run`. It evaluates expressions in them (`github`,
/// `vars` and `inputs`, and at job level `needs`, `strategy` and `matrix` too); mockci refuses them.
pub(super) fn run_defaults(map: &Mapping) -> Result<RunDefaults> {
    let Some(defaults) = map.get("defaults") else {
        return Ok(RunDefaults::default());
    };
    check_keys(
        defaults
            .as_mapping()
            .context("`defaults` must be a mapping")?,
        &["run"],
        "defaults",
    )?;
    let run = match defaults.get("run") {
        None => return Ok(RunDefaults::default()),
        Some(Yaml::Mapping(run)) => run,
        Some(_) => bail!("`defaults.run` must be a mapping"),
    };
    check_keys(run, &["shell", "working-directory"], "defaults.run")?;
    let value = |key: &str| -> Result<Option<String>> {
        let value = optional_scalar(run, key)?;
        if value.as_deref().is_some_and(|value| value.contains("${{")) {
            bail!("mockci doesn't evaluate expressions in `defaults.run.{key}` yet");
        }
        Ok(value)
    };
    Ok(RunDefaults {
        shell: value("shell")?,
        working_directory: value("working-directory")?,
    })
}

/// The job's environment name as written: `environment: <name>`, or the `name` of
/// `environment: { name, url, deployment }`.
pub(super) fn environment(map: &Mapping) -> Result<Option<String>> {
    match map.get("environment") {
        None => Ok(None),
        Some(Yaml::Mapping(environment)) => {
            check_keys(environment, &["name", "url", "deployment"], "environment")?;
            let name =
                optional_scalar(environment, "name")?.context("`environment` has no `name`")?;
            crate::expr::check_interpolation(&name)?;
            Ok(Some(name))
        }
        Some(other) => {
            let name = scalar(other).context("`environment` must be a name or a mapping")?;
            crate::expr::check_interpolation(&name)?;
            Ok(Some(name))
        }
    }
}

/// A job's `continue-on-error`. GitHub takes an expression too, most often one that reads the
/// matrix (`${{ matrix.experimental }}`) so that some entries may fail; mockci takes only true or
/// false.
pub(super) fn job_continue_on_error(map: &Mapping) -> Result<bool> {
    match map.get("continue-on-error") {
        Some(Yaml::String(text)) if text.contains("${{") => bail!(
            "mockci doesn't evaluate an expression in a job's `continue-on-error` (`{text}`), such \
             as one that lets some entries of a GitHub matrix fail: write true or false"
        ),
        _ => optional_bool(map, "continue-on-error"),
    }
}
