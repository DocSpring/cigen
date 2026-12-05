//! A GitHub Actions workflow file, parsed strictly: a key mockci doesn't know is an error,
//! so a misspelt or misplaced key in generated output fails the test instead of being
//! silently ignored.

use crate::permissions::grants_id_token;
use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value as Yaml};
use std::collections::BTreeMap;
use std::path::Path;

mod rules;

use crate::services::{self, Service};
use crate::yaml::{check_keys, optional_bool, optional_scalar, scalar, string_map};
use rules::{JOB_KEYS, STEP_KEYS, WORKFLOW_KEYS, check_runner_label};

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
    /// `timeout-minutes`, as written (see `Job::timeout_minutes`).
    pub timeout_minutes: Option<String>,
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
    let workflow_defaults = rules::run_defaults(&root).context("in the workflow's `defaults`")?;
    let mut jobs = BTreeMap::new();
    for (id, job) in jobs_map {
        let id = scalar(id).context("job ids must be strings")?;
        let mut parsed = parse_job(&id, job).with_context(|| format!("in job `{id}`"))?;
        // A job's own `permissions` replace the workflow's entirely.
        parsed.id_token = grants_id_token(job.get("permissions"))
            .with_context(|| format!("in job `{id}`"))?
            .unwrap_or(workflow_id_token);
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
    let has_matrix = map
        .get("strategy")
        .is_some_and(|strategy| strategy.get("matrix").is_some());
    let runs_on = match map.get("runs-on").context("job has no `runs-on`")? {
        Yaml::Sequence(labels) => labels
            .iter()
            .map(|label| scalar(label).context("in `runs-on`"))
            .collect::<Result<Vec<_>>>()?,
        label => vec![scalar(label).context("in `runs-on`")?],
    };
    if runs_on.is_empty() {
        bail!("`runs-on` names no runner label");
    }
    for label in &runs_on {
        check_runner_label(label)?;
    }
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
        continue_on_error: optional_bool(map, "continue-on-error")?,
        timeout_minutes: rules::timeout_minutes(map)?,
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
        timeout_minutes: rules::timeout_minutes(map)?,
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
    fn runs_on_takes_one_label_or_a_list() {
        let workflow = parse(MINIMAL).unwrap();
        assert_eq!(workflow.jobs["a"].runs_on, ["ubuntu-latest"]);
        let text = MINIMAL.replace("ubuntu-latest", "[self-hosted, linux]");
        let job = &parse(&text).unwrap().jobs["a"];
        assert_eq!(job.runs_on, ["self-hosted", "linux"]);
        assert_eq!(job.runner_os(), "Linux");
        let text = MINIMAL.replace("ubuntu-latest", "[self-hosted, Windows]");
        assert_eq!(parse(&text).unwrap().jobs["a"].runner_os(), "Windows");
        for bad in ["[]", "[self-hosted, 'ubuntu:24.04']"] {
            let text = MINIMAL.replace("ubuntu-latest", bad);
            assert!(parse(&text).is_err(), "{bad}");
        }
    }

    #[test]
    fn checks_timeout_minutes() {
        for (value, accepted) in [
            ("30", true),
            ("1.5", true),
            ("'${{ inputs.minutes }}'", true),
            ("banana", false),
            ("0", false),
            ("-5", false),
            ("[1]", false),
        ] {
            let text = MINIMAL.replace(
                "    steps:",
                &format!("    timeout-minutes: {value}\n    steps:"),
            );
            assert_eq!(parse(&text).is_ok(), accepted, "timeout-minutes: {value}");
            let text = MINIMAL.replace(
                "    - run: echo hi",
                &format!("    - run: echo hi\n      timeout-minutes: {value}"),
            );
            assert_eq!(
                parse(&text).is_ok(),
                accepted,
                "step timeout-minutes: {value}"
            );
        }
    }

    #[test]
    fn rejects_needs_on_a_missing_job() {
        let text = MINIMAL.replace("    steps:", "    needs: [b]\n    steps:");
        assert!(format!("{:#}", parse(&text).unwrap_err()).contains("doesn't exist"));
    }
}
