//! A workflow in a CircleCI config: its `when` and its jobs with `requires`, `name`, branch and
//! tag filters, `type: approval` and `context`.

use super::config::{Requirement, Workflow, WorkflowJob, as_mapping};
use super::tag_filter::TagFilter;
use crate::yaml::{check_keys, optional_scalar, scalar};
use anyhow::{Context, Result, bail};
use serde_yaml::Value as Yaml;

pub fn workflow(body: &Yaml) -> Result<Workflow> {
    let body = as_mapping(body, "a workflow")?;
    check_keys(body, &["jobs", "when"], "workflow")?;
    let Some(Yaml::Sequence(entries)) = body.get("jobs") else {
        bail!("`jobs` must be a list");
    };
    let jobs = entries
        .iter()
        .map(|entry| match entry {
            Yaml::String(job) => Ok(WorkflowJob {
                job: job.clone(),
                name: job.clone(),
                requires: Vec::new(),
                branches_only: Vec::new(),
                branches_ignore: Vec::new(),
                tags: None,
                approval: false,
                contexts: Vec::new(),
            }),
            Yaml::Mapping(single) if single.len() == 1 => {
                let (job, settings) = single.iter().next().unwrap();
                let job = scalar(job)?;
                workflow_job(job.clone(), settings).with_context(|| format!("in `{job}`"))
            }
            other => bail!("a workflow job must be a name or a one-key mapping, found {other:?}"),
        })
        .collect::<Result<_>>()?;
    Ok(Workflow {
        when: body.get("when").cloned(),
        jobs,
    })
}

fn workflow_job(job: String, settings: &Yaml) -> Result<WorkflowJob> {
    let settings = as_mapping(settings, "a workflow job's settings")?;
    check_keys(
        settings,
        &["requires", "name", "filters", "type", "context"],
        "workflow job",
    )?;
    let approval = match optional_scalar(settings, "type")?.as_deref() {
        None => false,
        Some("approval") => true,
        Some(other) => bail!("`type` must be `approval`, found `{other}`"),
    };
    let requires = match settings.get("requires") {
        None => Vec::new(),
        Some(Yaml::Sequence(items)) => items.iter().map(requirement).collect::<Result<_>>()?,
        Some(other) => bail!("`requires` must be a list, found {other:?}"),
    };
    let (mut only, mut ignore) = (Vec::new(), Vec::new());
    let mut tags = None;
    if let Some(filters) = settings.get("filters") {
        let filters = as_mapping(filters, "`filters`")?;
        check_keys(filters, &["branches", "tags"], "filters")?;
        if let Some(filter) = filters.get("tags") {
            let filter = as_mapping(filter, "`filters.tags`")?;
            check_keys(filter, &["only", "ignore"], "tag filter")?;
            tags = Some(TagFilter {
                only: string_list(filter.get("only"))?,
                ignore: string_list(filter.get("ignore"))?,
            });
        }
        if let Some(branches) = filters.get("branches") {
            let branches = as_mapping(branches, "`filters.branches`")?;
            check_keys(branches, &["only", "ignore"], "branch filter")?;
            only = string_list(branches.get("only"))?;
            ignore = string_list(branches.get("ignore"))?;
        }
    }
    Ok(WorkflowJob {
        name: optional_scalar(settings, "name")?.unwrap_or_else(|| job.clone()),
        job,
        requires,
        branches_only: only,
        branches_ignore: ignore,
        tags,
        approval,
        contexts: string_list(settings.get("context"))?,
    })
}

fn string_list(value: Option<&Yaml>) -> Result<Vec<String>> {
    match value {
        None => Ok(Vec::new()),
        Some(Yaml::Sequence(items)) => items.iter().map(scalar).collect(),
        Some(single) => Ok(vec![scalar(single)?]),
    }
}

/// The statuses a requirement can name. `terminal` stands for all of them.
pub const STATUSES: &[&str] = &["success", "failed", "canceled", "unauthorized", "not_run"];

/// `build`, `build: failed`, `build: [success, failed]` or `build: terminal`.
fn requirement(item: &Yaml) -> Result<Requirement> {
    let (job, statuses) = match item {
        Yaml::Mapping(single) if single.len() == 1 => {
            let (job, statuses) = single.iter().next().unwrap();
            (scalar(job)?, string_list(Some(statuses))?)
        }
        other => (scalar(other)?, vec!["success".to_string()]),
    };
    let mut expanded = Vec::new();
    for status in statuses {
        if status == "terminal" {
            expanded.extend(STATUSES.iter().map(|s| s.to_string()));
        } else if STATUSES.contains(&status.as_str()) {
            expanded.push(status);
        } else {
            bail!(
                "`requires` status `{status}` for `{job}` isn't one of {}, or terminal",
                STATUSES.join(", ")
            );
        }
    }
    Ok(Requirement {
        job,
        statuses: expanded,
    })
}
