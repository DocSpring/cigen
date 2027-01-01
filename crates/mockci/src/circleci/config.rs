//! A CircleCI 2.1 config, as far as mockci models it. Unknown keys are errors, so a test can't
//! pass because something was silently ignored.

use super::workflow_config::workflow;
use crate::yaml::{check_keys, optional_bool, optional_scalar, scalar, string_map};
use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value as Yaml};
use std::collections::BTreeMap;

/// The orb mockci runs natively, and the alias it has to be declared under.
pub const CONTINUATION_ORB: &str = "circleci/continuation";

#[derive(Debug, Clone)]
pub struct Config {
    pub setup: bool,
    pub parameters: BTreeMap<String, Parameter>,
    pub commands: BTreeMap<String, Command>,
    pub jobs: BTreeMap<String, Job>,
    pub workflows: BTreeMap<String, Workflow>,
    /// Whether `continuation: circleci/continuation@...` is declared.
    pub has_continuation_orb: bool,
}

#[derive(Debug, Clone)]
pub struct Parameter {
    pub kind: String,
    pub default: Option<Yaml>,
    pub allowed: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Command {
    pub parameters: BTreeMap<String, Parameter>,
    pub steps: Vec<Yaml>,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub working_directory: Option<String>,
    /// How many containers run the job's steps, each with its own `CIRCLE_NODE_INDEX`.
    pub parallelism: u32,
    /// The first `docker` image, which the steps run in.
    pub image: String,
    pub environment: BTreeMap<String, String>,
    pub steps: Vec<Yaml>,
}

#[derive(Debug, Clone)]
pub struct Workflow {
    /// `when:` as written: a boolean or `<< pipeline.parameters.x >>`.
    pub when: Option<Yaml>,
    pub jobs: Vec<WorkflowJob>,
}

/// A job another job requires, and the statuses it may finish with (`success` unless the
/// config lists others).
#[derive(Debug, Clone)]
pub struct Requirement {
    pub job: String,
    pub statuses: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct WorkflowJob {
    /// The job definition it runs.
    pub job: String,
    /// Its name in the workflow (`name:`, or the job's).
    pub name: String,
    pub requires: Vec<Requirement>,
    pub branches_only: Vec<String>,
    pub branches_ignore: Vec<String>,
    /// Its `filters.tags`: without one it never runs in a tag pipeline.
    pub tags: Option<super::tag_filter::TagFilter>,
    /// `type: approval`: a hold, approved unless a test holds it (`Simulator::hold_approval`).
    /// It runs no job definition.
    pub approval: bool,
    /// Its `context`: the contexts whose variables the job gets (`Simulator::circleci_context`).
    pub contexts: Vec<String>,
}

pub fn parse(text: &str) -> Result<Config> {
    let root: Yaml = serde_yaml::from_str(text).context("parsing the config")?;
    let Yaml::Mapping(root) = root else {
        bail!("a CircleCI config must be a mapping");
    };
    check_keys(
        &root,
        &[
            "version",
            "setup",
            "parameters",
            "orbs",
            "commands",
            "jobs",
            "workflows",
        ],
        "top-level",
    )?;
    let version = optional_scalar(&root, "version")?;
    if version.as_deref() != Some("2.1") {
        bail!("mockci models `version: 2.1` only, found {version:?}");
    }
    let mut has_continuation_orb = false;
    for (alias, reference) in mapping(&root, "orbs")? {
        let reference = scalar(&reference)?;
        let alias = scalar(&alias)?;
        let Some((name, _version)) = reference.split_once('@') else {
            bail!("orb `{alias}` must pin a version (`{reference}`)");
        };
        if name != CONTINUATION_ORB || alias != "continuation" {
            bail!(
                "mockci runs only `continuation: {CONTINUATION_ORB}@<version>`, not `{alias}: {reference}`"
            );
        }
        has_continuation_orb = true;
    }
    let config = Config {
        setup: optional_bool(&root, "setup")?,
        parameters: parameters(&root).context("in `parameters`")?,
        commands: mapping(&root, "commands")?
            .into_iter()
            .map(|(name, body)| {
                let name = scalar(&name)?;
                let command = command(&body).with_context(|| format!("in command `{name}`"))?;
                Ok((name, command))
            })
            .collect::<Result<_>>()?,
        jobs: mapping(&root, "jobs")?
            .into_iter()
            .map(|(name, body)| {
                let name = scalar(&name)?;
                let job = job(&body).with_context(|| format!("in job `{name}`"))?;
                Ok((name, job))
            })
            .collect::<Result<_>>()?,
        workflows: mapping(&root, "workflows")?
            .into_iter()
            .map(|(name, body)| {
                let name = scalar(&name)?;
                let workflow = workflow(&body).with_context(|| format!("in workflow `{name}`"))?;
                Ok((name, workflow))
            })
            .collect::<Result<_>>()?,
        has_continuation_orb,
    };
    for (name, workflow) in &config.workflows {
        for entry in &workflow.jobs {
            if !entry.approval && !config.jobs.contains_key(&entry.job) {
                bail!(
                    "workflow `{name}` runs job `{}`, which isn't defined",
                    entry.job
                );
            }
        }
    }
    if config.setup && config.workflows.len() != 1 {
        bail!(
            "a setup config must have exactly one workflow, found {}",
            config.workflows.len()
        );
    }
    Ok(config)
}

fn mapping(map: &Mapping, key: &str) -> Result<Mapping> {
    match map.get(key) {
        None | Some(Yaml::Null) => Ok(Mapping::new()),
        Some(Yaml::Mapping(entries)) => Ok(entries.clone()),
        Some(other) => bail!("`{key}` must be a mapping, found {other:?}"),
    }
}

pub(super) fn as_mapping<'a>(value: &'a Yaml, what: &str) -> Result<&'a Mapping> {
    value
        .as_mapping()
        .with_context(|| format!("{what} must be a mapping, found {value:?}"))
}

fn parameters(map: &Mapping) -> Result<BTreeMap<String, Parameter>> {
    mapping(map, "parameters")?
        .iter()
        .map(|(name, body)| {
            let name = scalar(name)?;
            let body = as_mapping(body, &format!("parameter `{name}`"))?;
            check_keys(
                body,
                &["type", "default", "description", "enum"],
                "parameter",
            )?;
            let kind = optional_scalar(body, "type")?
                .with_context(|| format!("parameter `{name}` needs a `type`"))?;
            if !["string", "boolean", "integer", "enum"].contains(&kind.as_str()) {
                bail!("parameter `{name}`: mockci doesn't model `type: {kind}`");
            }
            let allowed = match body.get("enum") {
                None => Vec::new(),
                Some(Yaml::Sequence(values)) => values.iter().map(scalar).collect::<Result<_>>()?,
                Some(other) => bail!("parameter `{name}`: `enum` must be a list, found {other:?}"),
            };
            Ok((
                name,
                Parameter {
                    kind,
                    default: body.get("default").cloned(),
                    allowed,
                },
            ))
        })
        .collect()
}

fn steps(map: &Mapping) -> Result<Vec<Yaml>> {
    match map.get("steps") {
        Some(Yaml::Sequence(steps)) => Ok(steps.clone()),
        other => bail!("`steps` must be a list, found {other:?}"),
    }
}

fn command(body: &Yaml) -> Result<Command> {
    let body = as_mapping(body, "a command")?;
    check_keys(body, &["description", "parameters", "steps"], "command")?;
    Ok(Command {
        parameters: parameters(body)?,
        steps: steps(body)?,
    })
}

fn job(body: &Yaml) -> Result<Job> {
    let body = as_mapping(body, "a job")?;
    check_keys(
        body,
        &[
            "docker",
            "resource_class",
            "parallelism",
            "working_directory",
            "environment",
            "steps",
        ],
        "job",
    )?;
    // The first image is the one steps run in; its `environment` comes before the job's.
    let (image, mut environment) = match body.get("docker") {
        Some(Yaml::Sequence(images)) if !images.is_empty() => {
            let first = as_mapping(&images[0], "a docker image")?;
            check_keys(first, &["image", "environment", "auth"], "docker image")?;
            let image = optional_scalar(first, "image")?.context("a docker image needs `image`")?;
            (image, string_map(first, "environment")?)
        }
        other => {
            bail!("mockci models docker jobs only: `docker` must list images, found {other:?}")
        }
    };
    environment.extend(string_map(body, "environment")?);
    let parallelism = match body.get("parallelism") {
        None => 1,
        Some(Yaml::Number(n)) => n
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n >= 1)
            .with_context(|| format!("`parallelism` must be a whole number from 1, found {n}"))?,
        Some(other) => bail!("mockci models a number for `parallelism`, found {other:?}"),
    };
    Ok(Job {
        working_directory: optional_scalar(body, "working_directory")?,
        parallelism,
        image,
        environment,
        steps: steps(body)?,
    })
}
