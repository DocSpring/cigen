//! Local composite actions: `uses: ./path` from the job's workspace (it needs a checkout first),
//! and `uses: $/path`, the workflow's own repository at the run's commit (no checkout needed).
//!
//! mockci runs a composite action as GitHub's runner does: its `inputs` (each `with:` value, else
//! the input's `default`, else empty), its steps' `if:`, `id`, `env`, `with`, `continue-on-error` and `${{ }}`
//! expressions, with the `inputs` context and a `steps` context of the action's own steps, its
//! `run` steps (each with its `shell:`, as GitHub requires), the actions mockci simulates
//! (`actions/cache/restore` and the rest), local actions it uses in turn, and its `outputs`,
//! evaluated after its last step. What a step writes to `GITHUB_ENV` and `GITHUB_PATH` reaches
//! the action's later steps and, as on GitHub, the job's. `${{ github.action_path }}` and
//! `GITHUB_ACTION_PATH` name the action's directory.
//!
//! A local action with no `action.yml` fails its step, as GitHub fails it ("Can't find
//! 'action.yml'"). An input the action doesn't declare is an error (GitHub only warns).
//!
//! The action's steps appear in the job's report after the step that used it, each marked with
//! that step's name (`StepReport::action`), as GitHub's log shows them nested under it; a step
//! whose `if` skipped the action lists them as skipped. They never enter the job's `steps`
//! context.

use crate::actions::ActionResult;
use crate::expr::{self, Scope, Value};
use crate::job::JobContext;
use crate::report::{Outcome, StepReport};
use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value as Yaml};
use std::collections::BTreeMap;

mod files;
mod inputs;
mod scope;
use files::{directory, display_name, load, report, yaml_string};

/// Whether `uses` names a local action.
pub fn is_local(uses: &str) -> bool {
    uses.starts_with("./") || uses.starts_with("$/")
}

/// What a step that runs an action needs from the job.
pub struct Caller<'a> {
    pub ctx: &'a JobContext<'a>,
    /// The step's scope: its contexts, and the job's status.
    pub scope: &'a Scope,
    /// The step's process environment (the runner's defaults, the job's `env`, the step's own).
    pub env: &'a BTreeMap<String, String>,
    pub path: &'a [String],
    /// The step's name in the job's report.
    pub name: &'a str,
}

/// Runs the local action `uses` with `with`.
pub fn run(uses: &str, with: &BTreeMap<String, String>, caller: &Caller) -> Result<ActionResult> {
    let mut run = Run {
        caller,
        env: BTreeMap::new(),
        path: Vec::new(),
        log: String::new(),
        reports: Vec::new(),
    };
    let Some(outputs) = run.action(uses, with, 0)? else {
        return Ok(ActionResult {
            env: run.env,
            path: run.path,
            steps: run.reports,
            ..ActionResult::failed(run.log)
        });
    };
    Ok(ActionResult {
        outputs,
        env: run.env,
        path: run.path,
        steps: run.reports,
        ..ActionResult::ok(run.log)
    })
}

/// The steps of the local action `uses`, each reported skipped, for a step whose `if` skipped
/// it. None when the action can't be read.
pub fn skipped_steps(uses: &str, ctx: &JobContext, name: &str) -> Vec<StepReport> {
    let Ok(Some((_, action))) = directory(uses, ctx).and_then(|dir| load(uses, &dir)) else {
        return Vec::new();
    };
    let steps = action
        .get("runs")
        .and_then(|runs| runs.get("steps"))
        .and_then(Yaml::as_sequence)
        .cloned()
        .unwrap_or_default();
    steps
        .iter()
        .map(|step| {
            report(
                step,
                display_name(step),
                Outcome::Skipped,
                Outcome::Skipped,
                String::new(),
                name,
            )
        })
        .collect()
}

struct Run<'a> {
    caller: &'a Caller<'a>,
    /// What the action's steps wrote to `GITHUB_ENV` and `GITHUB_PATH`, for the job.
    env: BTreeMap<String, String>,
    path: Vec<String>,
    log: String,
    reports: Vec<StepReport>,
}

impl Run<'_> {
    /// Runs one action: its outputs, or None when a step failed it.
    fn action(
        &mut self,
        uses: &str,
        with: &BTreeMap<String, String>,
        depth: usize,
    ) -> Result<Option<BTreeMap<String, String>>> {
        if depth > 10 {
            bail!("`uses: {uses}`: local actions nest more than 10 deep");
        }
        let ctx = self.caller.ctx;
        let dir = directory(uses, ctx)?;
        let Some((_, action)) = load(uses, &dir)? else {
            self.log.push_str(&format!(
                "##[error]Can't find 'action.yml', 'action.yaml' or 'Dockerfile' under '{}'. Did you forget to run actions/checkout before running your local action?\n",
                dir.display()
            ));
            return Ok(None);
        };
        let runs = action.get("runs").context("the action has no `runs`")?;
        if runs.get("using").and_then(Yaml::as_str) != Some("composite") {
            bail!("`uses: {uses}`: mockci runs only composite local actions");
        }
        let steps = runs
            .get("steps")
            .and_then(Yaml::as_sequence)
            .context("a composite action needs `steps`")?;
        let inputs = inputs::resolve(uses, &action, with)?;
        let action_path = dir.to_string_lossy().into_owned();
        let mut own_steps: BTreeMap<String, Value> = BTreeMap::new();
        let mut failed = false;
        for step in steps {
            let step = step
                .as_mapping()
                .with_context(|| format!("`uses: {uses}`: a step isn't a mapping"))?;
            for key in step.keys() {
                let key = key.as_str().unwrap_or_default();
                if ![
                    "run",
                    "shell",
                    "name",
                    "env",
                    "id",
                    "if",
                    "uses",
                    "with",
                    "continue-on-error",
                ]
                .contains(&key)
                {
                    bail!("`uses: {uses}`: mockci doesn't simulate `{key}` in a composite step");
                }
            }
            let mut scope = self.scope(&inputs, &own_steps, failed, &BTreeMap::new());
            let name = display_name(&Yaml::Mapping(step.clone()));
            let condition = step.get("if").and_then(Yaml::as_str);
            if !expr::evaluate_condition(condition, &scope)? {
                self.record(
                    step,
                    &name,
                    (Outcome::Skipped, Outcome::Skipped),
                    String::new(),
                    &mut own_steps,
                    None,
                );
                continue;
            }
            let mut step_env = BTreeMap::new();
            if let Some(Yaml::Mapping(extra)) = step.get("env") {
                for (key, value) in extra {
                    let key = key.as_str().context("an `env` key must be a string")?;
                    let value = yaml_string(value);
                    step_env.insert(key.to_string(), expr::interpolate(&value, &scope)?);
                }
            }
            scope = self.scope(&inputs, &own_steps, failed, &step_env);
            let (success, log, outputs) =
                if let Some(nested) = step.get("uses").and_then(Yaml::as_str) {
                    self.uses(uses, nested, step, &scope, depth)?
                } else {
                    self.shell(uses, step, &scope, &step_env, &action_path)?
                };
            // A failed step with `continue-on-error` concludes `success`, and the action goes on
            // as if it passed, as on GitHub; its `outcome` stays `failure`.
            let continues = match step.get("continue-on-error") {
                Some(Yaml::Bool(flag)) => *flag,
                Some(other) => expr::interpolate(&yaml_string(other), &scope)? == "true",
                None => false,
            };
            let (outcome, conclusion) = match (success, continues) {
                (true, _) => (Outcome::Success, Outcome::Success),
                (false, true) => (Outcome::Failure, Outcome::Success),
                (false, false) => {
                    failed = true;
                    (Outcome::Failure, Outcome::Failure)
                }
            };
            self.log.push_str(&log);
            self.record(
                step,
                &name,
                (outcome, conclusion),
                log,
                &mut own_steps,
                Some(outputs),
            );
        }
        if failed {
            return Ok(None);
        }
        let scope = self.scope(&inputs, &own_steps, false, &BTreeMap::new());
        let mut outputs = BTreeMap::new();
        if let Some(Yaml::Mapping(declared)) = action.get("outputs") {
            for (name, output) in declared {
                let name = name.as_str().context("an output's name must be a string")?;
                let value = output.get("value").map(yaml_string).unwrap_or_default();
                outputs.insert(name.to_string(), expr::interpolate(&value, &scope)?);
            }
        }
        Ok(Some(outputs))
    }

    /// A nested `uses:` step: another local action, or one mockci simulates.
    fn uses(
        &mut self,
        uses: &str,
        nested: &str,
        step: &Mapping,
        scope: &Scope,
        depth: usize,
    ) -> Result<(bool, String, BTreeMap<String, String>)> {
        let mut with = BTreeMap::new();
        if let Some(Yaml::Mapping(given)) = step.get("with") {
            for (key, value) in given {
                let key = key.as_str().context("a `with` key must be a string")?;
                with.insert(
                    key.to_string(),
                    expr::interpolate(&yaml_string(value), scope)?,
                );
            }
        }
        if is_local(nested) {
            let before = self.log.len();
            let outputs = self.action(nested, &with, depth + 1)?;
            let log = self.log.split_off(before);
            return Ok((outputs.is_some(), log, outputs.unwrap_or_default()));
        }
        let result = crate::actions::run(nested, &with, self.caller.ctx)?;
        if result.post.is_some() {
            bail!(
                "`uses: {uses}` uses `{nested}` with a post step, which mockci doesn't run inside an action"
            );
        }
        self.env.extend(result.env);
        Ok((result.success, result.log, result.outputs))
    }

    /// A `run:` step, with its `shell:`.
    fn shell(
        &mut self,
        uses: &str,
        step: &Mapping,
        scope: &Scope,
        step_env: &BTreeMap<String, String>,
        action_path: &str,
    ) -> Result<(bool, String, BTreeMap<String, String>)> {
        let script = step
            .get("run")
            .and_then(Yaml::as_str)
            .context("a composite step needs `run` or `uses`")?
            .replace("${{ github.action_path }}", action_path);
        let script = expr::interpolate(&script, scope)
            .with_context(|| format!("`uses: {uses}`: a step's `run`"))?;
        let shell = step
            .get("shell")
            .and_then(Yaml::as_str)
            .context("a composite `run` step needs `shell:`")?;
        let mut env = self.caller.env.clone();
        env.extend(self.env.clone());
        env.extend(step_env.clone());
        env.insert("GITHUB_ACTION_PATH".into(), action_path.to_string());
        let mut path = self.caller.path.to_vec();
        path.extend(self.path.clone());
        let ctx = self.caller.ctx;
        let result = crate::shell::run(
            &script,
            Some(shell),
            &ctx.workspace,
            &env,
            &path,
            &ctx.temp,
            None,
        )?;
        self.env.extend(result.env);
        self.path.extend(result.path);
        Ok((result.success, result.log, result.outputs))
    }
}
