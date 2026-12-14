//! Reading a local action: where it is, its file, and how its steps are named and reported.

use crate::job::JobContext;
use crate::report::{Outcome, StepReport};
use anyhow::{Context, Result, bail};
use serde_yaml::Value as Yaml;
use std::path::{Path, PathBuf};

pub(super) fn report(
    step: &Yaml,
    name: String,
    outcome: Outcome,
    conclusion: Outcome,
    log: String,
    action: &str,
) -> StepReport {
    StepReport {
        name,
        id: step.get("id").and_then(Yaml::as_str).map(str::to_string),
        outcome,
        conclusion,
        log,
        action: Some(action.to_string()),
    }
}

/// A composite step's name as GitHub shows it: its `name`, else `Run` and its action or the
/// first line of its script.
pub(super) fn display_name(step: &Yaml) -> String {
    if let Some(name) = step.get("name").and_then(Yaml::as_str) {
        return name.to_string();
    }
    if let Some(uses) = step.get("uses").and_then(Yaml::as_str) {
        return format!("Run {uses}");
    }
    let run = step.get("run").and_then(Yaml::as_str).unwrap_or_default();
    format!("Run {}", run.lines().next().unwrap_or_default())
}

/// A YAML scalar as the string GitHub reads it as.
pub(super) fn yaml_string(value: &Yaml) -> String {
    match value {
        Yaml::String(text) => text.clone(),
        Yaml::Bool(flag) => flag.to_string(),
        Yaml::Number(number) => number.to_string(),
        Yaml::Null => String::new(),
        other => serde_yaml::to_string(other).unwrap_or_default(),
    }
}

/// The action's file and contents, or None when the directory holds no `action.yml`.
pub(super) fn load(uses: &str, dir: &Path) -> Result<Option<(PathBuf, Yaml)>> {
    let Some(file) = ["action.yml", "action.yaml"]
        .iter()
        .map(|name| dir.join(name))
        .find(|file| file.is_file())
    else {
        return Ok(None);
    };
    let action: Yaml = serde_yaml::from_str(&std::fs::read_to_string(&file)?)
        .with_context(|| format!("`uses: {uses}`: {} isn't valid YAML", file.display()))?;
    Ok(Some((file, action)))
}

/// The action's directory: in the workspace for `./`, in a copy of the repository at the run's
/// commit for `$/`.
pub(super) fn directory(uses: &str, ctx: &JobContext) -> Result<PathBuf> {
    if uses.contains('@') {
        bail!("`uses: {uses}`: a local action can't name a ref");
    }
    if let Some(relative) = uses.strip_prefix("./") {
        return Ok(ctx.workspace.join(relative));
    }
    let relative = uses.strip_prefix("$/").unwrap_or_default();
    Ok(self_repository(ctx)?.join(relative))
}

/// The workflow's repository at the run's commit, cloned once per job beside its workspace.
fn self_repository(ctx: &JobContext) -> Result<PathBuf> {
    let dir = ctx.temp.join("self-repository");
    if !dir.join(".git").is_dir() {
        let repo = ctx.sim.repo.to_string_lossy().into_owned();
        let target = dir.to_string_lossy().into_owned();
        crate::git::run(
            &["clone", "--quiet", &repo, &target],
            Path::new(&ctx.sim.repo),
        )?;
        crate::git::run(&["checkout", "--quiet", "--detach", ctx.event.sha()], &dir)?;
    }
    Ok(dir)
}
