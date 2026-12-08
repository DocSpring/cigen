//! A GitHub Actions workflow file, parsed strictly: a key mockci doesn't know is an error,
//! so a misspelt or misplaced key in generated output fails the test instead of being
//! silently ignored.

use crate::permissions::{grants_actions_read, grants_id_token};
use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value as Yaml};
use std::collections::BTreeMap;
use std::path::Path;

mod rules;
mod step_groups;

pub use step_groups::StepGroup;

use crate::services::{self, Service};
use crate::yaml::{check_keys, optional_bool, optional_scalar, scalar, string_map};
use rules::{JOB_KEYS, STEP_KEYS, WORKFLOW_KEYS, runner_labels};

#[derive(Debug, Clone)]
pub struct Workflow {
    pub name: String,
    pub on: Yaml,
    pub env: BTreeMap<String, String>,
    pub jobs: BTreeMap<String, Job>,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub id: String,
    /// The job's `name:`, which names its check run. Expressions in it aren't evaluated.
    pub name: Option<String>,
    /// Its runner labels: one, or the list a self-hosted runner must all have.
    pub runs_on: Vec<String>,
    pub container: Option<String>,
    pub needs: Vec<String>,
    pub condition: Option<String>,
    pub env: BTreeMap<String, String>,
    pub outputs: BTreeMap<String, String>,
    pub shell: Option<String>,
    /// `defaults.run.working-directory`: the job's, else the workflow's. A `run` step without
    /// its own runs there, relative to the workspace.
    pub working_directory: Option<String>,
    pub continue_on_error: bool,
    /// `timeout-minutes`, as written. mockci doesn't time anything; `Simulator::time_out_during`
    /// says when it runs out.
    pub timeout_minutes: Option<String>,
    /// `strategy`, when it sets a `matrix`: the job runs once per entry (`crate::matrix`).
    pub strategy: Option<crate::matrix::Strategy>,
    /// Whether the job may request an OIDC token (`id-token: write`, its own or the workflow's).
    pub id_token: bool,
    /// Whether the job's token may read the Actions API (`actions: read`, its own or the
    /// workflow's; GitHub's permissive default without either).
    pub actions_read: bool,
    pub steps: Vec<Step>,
    /// The job's service containers, by id. mockci starts none.
    pub services: BTreeMap<String, Service>,
    /// The environment's name as written (`environment: <name>` or `environment.name`), which
    /// may be an expression; one that comes to `''` names no environment.
    pub environment: Option<String>,
}

impl Job {
    /// The name of the check run GitHub reports for the job.
    pub fn check_name(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.id.clone())
    }
}

#[derive(Debug, Clone)]
pub struct Step {
    pub index: usize,
    pub id: Option<String>,
    pub name: Option<String>,
    pub uses: Option<String>,
    pub run: Option<String>,
    pub with: BTreeMap<String, String>,
    pub env: BTreeMap<String, String>,
    pub condition: Option<String>,
    pub shell: Option<String>,
    pub working_directory: Option<String>,
    pub continue_on_error: bool,
    /// `timeout-minutes`, as written (see `Job::timeout_minutes`).
    pub timeout_minutes: Option<String>,
    /// `background:` as written (`true`, or an expression evaluated when the step starts).
    pub background: Option<String>,
    /// A step that waits for, stops or groups background steps instead of running anything.
    pub group: Option<StepGroup>,
}

impl Step {
    /// The name GitHub shows for the step.
    pub fn display_name(&self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        if let Some(group) = &self.group {
            return group.display_name();
        }
        if let Some(uses) = &self.uses {
            return format!("Run {uses}");
        }
        let run = self.run.as_deref().unwrap_or_default();
        format!("Run {}", run.lines().next().unwrap_or_default())
    }
}

pub fn load(path: &Path) -> Result<Workflow> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading workflow {}", path.display()))?;
    parse(&text).with_context(|| format!("in workflow {}", path.display()))
}

pub fn parse(text: &str) -> Result<Workflow> {
    let root: Mapping = serde_yaml::from_str(text).context("workflow is not a YAML mapping")?;
    check_keys(&root, WORKFLOW_KEYS, "workflow")?;
    let on = root
        .get("on")
        .cloned()
        .context("workflow has no `on:` trigger")?;
    let Some(Yaml::Mapping(jobs_map)) = root.get("jobs") else {
        bail!("workflow has no `jobs:` mapping");
    };
    let workflow_id_token = grants_id_token(root.get("permissions"))?.unwrap_or(false);
    let workflow_actions_read = grants_actions_read(root.get("permissions"))?.unwrap_or(true);
    let workflow_defaults = rules::run_defaults(&root).context("in the workflow's `defaults`")?;
    let mut jobs = BTreeMap::new();
    for (id, job) in jobs_map {
        let id = scalar(id).context("job ids must be strings")?;
        let mut parsed = parse_job(&id, job).with_context(|| format!("in job `{id}`"))?;
        // A job's own `permissions` replace the workflow's entirely.
        parsed.id_token = grants_id_token(job.get("permissions"))
            .with_context(|| format!("in job `{id}`"))?
            .unwrap_or(workflow_id_token);
        parsed.actions_read = grants_actions_read(job.get("permissions"))
            .with_context(|| format!("in job `{id}`"))?
            .unwrap_or(workflow_actions_read);
        // GitHub takes the most specific `defaults.run`: the job's, then the workflow's, for each
        // key on its own.
        parsed.shell = parsed.shell.or_else(|| workflow_defaults.shell.clone());
        parsed.working_directory = parsed
            .working_directory
            .or_else(|| workflow_defaults.working_directory.clone());
        jobs.insert(id, parsed);
    }
    for job in jobs.values() {
        for need in &job.needs {
            if !jobs.contains_key(need) {
                bail!("job `{}` needs `{need}`, which doesn't exist", job.id);
            }
        }
    }
    Ok(Workflow {
        name: optional_scalar(&root, "name")?.unwrap_or_default(),
        on,
        env: string_map(&root, "env")?,
        jobs,
    })
}

fn parse_job(id: &str, job: &Yaml) -> Result<Job> {
    let Yaml::Mapping(map) = job else {
        bail!("job is not a mapping");
    };
    check_keys(map, JOB_KEYS, "job")?;
    let strategy = match map.get("strategy") {
        None => None,
        Some(Yaml::Mapping(strategy)) => {
            for key in strategy.keys() {
                let key = key.as_str().unwrap_or_default();
                if !matches!(key, "matrix" | "fail-fast" | "max-parallel") {
                    bail!("mockci doesn't model `strategy.{key}`");
                }
            }
            strategy
                .get("matrix")
                .map(|matrix| crate::matrix::Strategy {
                    matrix: matrix.clone(),
                    fail_fast: strategy.get("fail-fast").cloned(),
                    max_parallel: strategy.get("max-parallel").cloned(),
                })
        }
        Some(other) => bail!("`strategy` must be a mapping, got {other:?}"),
    };
    let runs_on = runner_labels(map.get("runs-on").context("job has no `runs-on`")?)?;
    let container = match map.get("container") {
        None => None,
        Some(Yaml::Mapping(container)) => optional_scalar(container, "image")?,
        Some(other) => Some(scalar(other).context("`container` must be an image or mapping")?),
    };
    let needs = match map.get("needs") {
        None => Vec::new(),
        Some(Yaml::Sequence(items)) => items.iter().map(scalar).collect::<Result<_>>()?,
        Some(other) => vec![scalar(other)?],
    };
    let Some(Yaml::Sequence(steps)) = map.get("steps") else {
        bail!("job has no `steps:` list");
    };
    let steps = steps
        .iter()
        .enumerate()
        .map(|(index, step)| {
            parse_step(index, step).with_context(|| format!("in step {}", index + 1))
        })
        .collect::<Result<Vec<_>>>()?;
    let defaults = rules::run_defaults(map)?;
    let name = optional_scalar(map, "name")?;
    if name.as_deref().is_some_and(|name| name.contains("${{")) {
        bail!("mockci doesn't evaluate expressions in a job's `name` yet");
    }
    if let Some(condition) = optional_scalar(map, "if")? {
        crate::expr::check_job_condition(&condition).with_context(|| format!("in job `{id}`"))?;
    }
    for text in string_map(map, "env")?
        .values()
        .chain(string_map(map, "outputs")?.values())
    {
        crate::expr::check_interpolation(text).with_context(|| format!("in job `{id}`"))?;
    }
    Ok(Job {
        id: id.to_string(),
        name,
        runs_on,
        container,
        needs,
        condition: optional_scalar(map, "if")?,
        env: string_map(map, "env")?,
        outputs: string_map(map, "outputs")?,
        shell: defaults.shell,
        working_directory: defaults.working_directory,
        continue_on_error: job_continue_on_error(map)?,
        timeout_minutes: rules::timeout_minutes(map)?,
        strategy,
        id_token: false,
        actions_read: true,
        steps,
        services: services::parse(map)?,
        environment: rules::environment(map)?,
    })
}

/// A job's `continue-on-error`. GitHub takes an expression too, most often one that reads the
/// matrix (`${{ matrix.experimental }}`) so that some entries may fail; mockci takes only true or
/// false.
fn job_continue_on_error(map: &Mapping) -> Result<bool> {
    match map.get("continue-on-error") {
        Some(Yaml::String(text)) if text.contains("${{") => bail!(
            "mockci doesn't evaluate an expression in a job's `continue-on-error` (`{text}`), such \
             as one that lets some entries of a GitHub matrix fail: write true or false"
        ),
        _ => optional_bool(map, "continue-on-error"),
    }
}

pub(crate) fn parse_step(index: usize, step: &Yaml) -> Result<Step> {
    let Yaml::Mapping(map) = step else {
        bail!("step is not a mapping");
    };
    if let Some(step) = step_groups::parse(index, map)? {
        return Ok(step);
    }
    check_keys(map, STEP_KEYS, "step")?;
    let step = Step {
        index,
        id: optional_scalar(map, "id")?,
        name: optional_scalar(map, "name")?,
        uses: optional_scalar(map, "uses")?,
        run: optional_scalar(map, "run")?,
        with: string_map(map, "with")?,
        env: string_map(map, "env")?,
        condition: optional_scalar(map, "if")?,
        shell: optional_scalar(map, "shell")?,
        working_directory: optional_scalar(map, "working-directory")?,
        continue_on_error: optional_bool(map, "continue-on-error")?,
        timeout_minutes: rules::timeout_minutes(map)?,
        background: step_groups::background(map)?,
        group: None,
    };
    match (&step.uses, &step.run) {
        (Some(_), Some(_)) => bail!("a step can't have both `uses` and `run`"),
        (None, None) => bail!("a step needs `uses` or `run`"),
        _ => {}
    }
    if let Some(condition) = &step.condition {
        crate::expr::check_condition(condition)?;
    }
    let texts = step
        .name
        .iter()
        .chain(&step.run)
        .chain(step.with.values())
        .chain(step.env.values());
    for text in texts {
        crate::expr::check_interpolation(text)
            .with_context(|| format!("in step `{}`", step.display_name()))?;
    }
    Ok(step)
}

#[cfg(test)]
mod tests;
