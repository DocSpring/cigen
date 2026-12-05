//! Local composite actions: `uses: ./path` from the job's workspace (it needs a checkout first),
//! and `uses: $/path`, the workflow's own repository at the run's commit (no checkout needed).
//!
//! mockci runs a composite action's `run` steps (each with its `shell:`, as GitHub requires) and
//! the local actions it uses in turn. `${{ github.action_path }}` and `GITHUB_ACTION_PATH` name
//! the action's directory. Anything else (inputs, `if:`, other actions) is refused.

use crate::actions::ActionResult;
use crate::job::JobContext;
use anyhow::{Context, Result, bail};
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Whether `uses` names a local action.
pub fn is_local(uses: &str) -> bool {
    uses.starts_with("./") || uses.starts_with("$/")
}

/// Runs the local action `uses` with the job's environment `env`.
pub fn run(
    uses: &str,
    with: &BTreeMap<String, String>,
    ctx: &JobContext,
    env: &BTreeMap<String, String>,
    path: &[String],
) -> Result<ActionResult> {
    if !with.is_empty() {
        bail!("`uses: {uses}`: mockci doesn't pass inputs to local actions");
    }
    let mut log = String::new();
    let mut env = env.clone();
    let success = run_action(uses, ctx, &mut env, path, &mut log, 0)?;
    Ok(ActionResult {
        success,
        log,
        ..ActionResult::ok("")
    })
}

fn run_action(
    uses: &str,
    ctx: &JobContext,
    env: &mut BTreeMap<String, String>,
    path: &[String],
    log: &mut String,
    depth: usize,
) -> Result<bool> {
    if depth > 10 {
        bail!("`uses: {uses}`: local actions nest more than 10 deep");
    }
    let dir = directory(uses, ctx)?;
    let file = ["action.yml", "action.yaml"]
        .iter()
        .map(|name| dir.join(name))
        .find(|file| file.is_file())
        .with_context(|| format!("`uses: {uses}`: no action.yml in {}", dir.display()))?;
    let action: Value = serde_yaml::from_str(&std::fs::read_to_string(&file)?)
        .with_context(|| format!("`uses: {uses}`: {} isn't valid YAML", file.display()))?;
    let runs = action.get("runs").context("the action has no `runs`")?;
    if runs.get("using").and_then(Value::as_str) != Some("composite") {
        bail!("`uses: {uses}`: mockci runs only composite local actions");
    }
    let steps = runs
        .get("steps")
        .and_then(Value::as_sequence)
        .context("a composite action needs `steps`")?;
    let action_path = dir.to_string_lossy().into_owned();
    for step in steps {
        if let Some(nested) = step.get("uses").and_then(Value::as_str) {
            if !is_local(nested) {
                bail!(
                    "`uses: {uses}` uses `{nested}`, which mockci doesn't simulate inside an action"
                );
            }
            if !run_action(nested, ctx, env, path, log, depth + 1)? {
                return Ok(false);
            }
            continue;
        }
        for key in step.as_mapping().into_iter().flat_map(|step| step.keys()) {
            let key = key.as_str().unwrap_or_default();
            if !["run", "shell", "name", "env"].contains(&key) {
                bail!("`uses: {uses}`: mockci doesn't simulate `{key}` in a composite step");
            }
        }
        let script = step
            .get("run")
            .and_then(Value::as_str)
            .context("a composite step needs `run` or `uses`")?
            .replace("${{ github.action_path }}", &action_path);
        if script.contains("${{") {
            bail!("`uses: {uses}`: mockci doesn't evaluate expressions in a composite step");
        }
        let shell = step
            .get("shell")
            .and_then(Value::as_str)
            .context("a composite `run` step needs `shell:`")?;
        let mut step_env = env.clone();
        step_env.insert("GITHUB_ACTION_PATH".into(), action_path.clone());
        if let Some(Value::Mapping(extra)) = step.get("env") {
            for (key, value) in extra {
                if let (Some(key), Some(value)) = (key.as_str(), value.as_str()) {
                    step_env.insert(key.into(), value.into());
                }
            }
        }
        let result = crate::shell::run(
            &script,
            Some(shell),
            &ctx.workspace,
            &step_env,
            path,
            &ctx.temp,
            None,
        )?;
        log.push_str(&result.log);
        env.extend(result.env);
        if !result.success {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The action's directory: in the workspace for `./`, in a copy of the repository at the run's
/// commit for `$/`.
fn directory(uses: &str, ctx: &JobContext) -> Result<PathBuf> {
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
