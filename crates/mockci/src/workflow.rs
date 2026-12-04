//! A GitHub Actions workflow file, parsed strictly: a key mockci doesn't know is an error,
//! so a misspelt or misplaced key in generated output fails the test instead of being
//! silently ignored.

use crate::permissions::grants_id_token;
use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value as Yaml};
use std::collections::BTreeMap;
use std::path::Path;

use crate::services::{self, Service};
use crate::yaml::{check_keys, optional_bool, optional_scalar, scalar, string_map};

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
    pub runs_on: String,
    pub container: Option<String>,
    pub needs: Vec<String>,
    pub condition: Option<String>,
    pub env: BTreeMap<String, String>,
    pub outputs: BTreeMap<String, String>,
    pub shell: Option<String>,
    /// `defaults.run.working-directory`, the job's or else the workflow's: where its `run:`
    /// steps start unless they set their own.
    pub working_directory: Option<String>,
    pub continue_on_error: bool,
    /// True when `strategy.matrix` is set; mockci can parse these but not run them yet.
    pub has_matrix: bool,
    /// Whether the job may request an OIDC token (`id-token: write`, its own or the workflow's).
    pub id_token: bool,
    pub steps: Vec<Step>,
    /// The job's service containers, by id. mockci starts none.
    pub services: BTreeMap<String, Service>,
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
}

impl Step {
    /// The name GitHub shows for the step.
    pub fn display_name(&self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        if let Some(uses) = &self.uses {
            return format!("Run {uses}");
        }
        let run = self.run.as_deref().unwrap_or_default();
        format!("Run {}", run.lines().next().unwrap_or_default())
    }
}

const WORKFLOW_KEYS: &[&str] = &[
    "name",
    "run-name",
    "on",
    "env",
    "jobs",
    "permissions",
    "concurrency",
    "defaults",
];
const JOB_KEYS: &[&str] = &[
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
const STEP_KEYS: &[&str] = &[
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
    let (default_shell, default_directory) =
        run_defaults(&root).context("in the workflow's `defaults`")?;
    let mut jobs = BTreeMap::new();
    for (id, job) in jobs_map {
        let id = scalar(id).context("job ids must be strings")?;
        let mut parsed = parse_job(&id, job).with_context(|| format!("in job `{id}`"))?;
        // A job's own `permissions` replace the workflow's entirely.
        parsed.id_token = grants_id_token(job.get("permissions"))
            .with_context(|| format!("in job `{id}`"))?
            .unwrap_or(workflow_id_token);
        // A job's own `defaults.run` keys win over the workflow's, key by key.
        parsed.shell = parsed.shell.or_else(|| default_shell.clone());
        parsed.working_directory = parsed
            .working_directory
            .or_else(|| default_directory.clone());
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

/// `defaults.run`'s `shell` and `working-directory` in a workflow or a job. Any other key is an
/// error, so a default mockci would ignore can't pass silently.
fn run_defaults(map: &Mapping) -> Result<(Option<String>, Option<String>)> {
    let Some(defaults) = map.get("defaults") else {
        return Ok((None, None));
    };
    let Yaml::Mapping(defaults) = defaults else {
        bail!("`defaults` must be a mapping");
    };
    check_keys(defaults, &["run"], "defaults")?;
    let Some(run) = defaults.get("run") else {
        return Ok((None, None));
    };
    let Yaml::Mapping(run) = run else {
        bail!("`defaults.run` must be a mapping");
    };
    check_keys(run, &["shell", "working-directory"], "defaults.run")?;
    Ok((
        optional_scalar(run, "shell")?,
        optional_scalar(run, "working-directory")?,
    ))
}

fn parse_job(id: &str, job: &Yaml) -> Result<Job> {
    let Yaml::Mapping(map) = job else {
        bail!("job is not a mapping");
    };
    check_keys(map, JOB_KEYS, "job")?;
    let has_matrix = map
        .get("strategy")
        .is_some_and(|strategy| strategy.get("matrix").is_some());
    let runs_on = optional_scalar(map, "runs-on")?.context("job has no `runs-on`")?;
    check_runner_label(&runs_on)?;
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
    let (shell, working_directory) = run_defaults(map).context("in the job's `defaults`")?;
    let name = optional_scalar(map, "name")?;
    if name.as_deref().is_some_and(|name| name.contains("${{")) {
        bail!("mockci doesn't evaluate expressions in a job's `name` yet");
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
        shell,
        working_directory,
        continue_on_error: optional_bool(map, "continue-on-error")?,
        has_matrix,
        id_token: false,
        steps,
        services: services::parse(map)?,
    })
}

fn parse_step(index: usize, step: &Yaml) -> Result<Step> {
    let Yaml::Mapping(map) = step else {
        bail!("step is not a mapping");
    };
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
    };
    match (&step.uses, &step.run) {
        (Some(_), Some(_)) => bail!("a step can't have both `uses` and `run`"),
        (None, None) => bail!("a step needs `uses` or `run`"),
        _ => {}
    }
    if let Some(condition) = &step.condition {
        crate::expr::check_condition(condition)?;
    }
    Ok(step)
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

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str =
        "on: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n    - run: echo hi\n";

    #[test]
    fn parses_a_minimal_workflow() {
        let workflow = parse(MINIMAL).unwrap();
        assert_eq!(workflow.jobs["a"].steps[0].display_name(), "Run echo hi");
    }

    #[test]
    fn rejects_unknown_keys() {
        let text = MINIMAL.replace("    steps:", "    enviroment: x\n    steps:");
        let error = format!("{:#}", parse(&text).unwrap_err());
        assert!(error.contains("unknown job key `enviroment`"), "{error}");
    }

    #[test]
    fn rejects_a_container_image_as_a_runner() {
        let text = MINIMAL.replace("ubuntu-latest", "ubuntu:latest");
        assert!(format!("{:#}", parse(&text).unwrap_err()).contains("container image"));
    }

    #[test]
    fn rejects_needs_on_a_missing_job() {
        let text = MINIMAL.replace("    steps:", "    needs: [b]\n    steps:");
        assert!(format!("{:#}", parse(&text).unwrap_err()).contains("doesn't exist"));
    }
}
