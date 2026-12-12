//! A CircleCI workflow's job entries, as `cigen plan` reads them: `build`, or
//! `build: { name, requires, type, ... }`.

use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

pub fn key(name: &str) -> Value {
    Value::String(name.to_string())
}

/// One entry of a workflow's `jobs` list.
pub struct Entry<'a> {
    /// The job it runs (the key under `jobs:`).
    pub job: String,
    /// What other entries' `requires` call it: its `name`, or the job.
    pub name: String,
    pub settings: Option<&'a Mapping>,
}

impl Entry<'_> {
    pub fn requires(&self) -> Result<Vec<String>> {
        match self.settings.and_then(|s| s.get(key("requires"))) {
            None => Ok(Vec::new()),
            Some(Value::Sequence(items)) => items.iter().map(required_name).collect(),
            Some(other) => bail!("`requires` must be a list, found {other:?}"),
        }
    }

    pub fn is_approval(&self) -> bool {
        self.settings
            .and_then(|s| s.get(key("type")))
            .and_then(Value::as_str)
            == Some("approval")
    }

    pub fn has(&self, setting: &str) -> bool {
        self.settings.is_some_and(|s| s.contains_key(key(setting)))
    }
}

pub fn entry(value: &Value) -> Result<Entry<'_>> {
    match value {
        Value::String(name) => Ok(Entry {
            job: name.clone(),
            name: name.clone(),
            settings: None,
        }),
        Value::Mapping(single) if single.len() == 1 => {
            let (job, settings) = single.iter().next().expect("one entry");
            let job = job
                .as_str()
                .context("a workflow job's name must be a string")?
                .to_string();
            let settings = match settings {
                Value::Mapping(settings) => Some(settings),
                Value::Null => None,
                other => bail!("job `{job}`'s settings must be a mapping, found {other:?}"),
            };
            let name = match settings.and_then(|s| s.get(key("name"))) {
                None => job.clone(),
                Some(Value::String(name)) => name.clone(),
                Some(other) => bail!("job `{job}`'s `name` must be a string, found {other:?}"),
            };
            Ok(Entry {
                job,
                name,
                settings,
            })
        }
        other => bail!("unexpected workflow job entry {other:?}"),
    }
}

/// The job a `requires` item names: `build`, or `build: <statuses>`.
pub fn required_name(item: &Value) -> Result<String> {
    match item {
        Value::String(name) => Ok(name.clone()),
        Value::Mapping(single) if single.len() == 1 => single
            .keys()
            .next()
            .and_then(Value::as_str)
            .map(str::to_string)
            .context("a `requires` item must name a job"),
        other => bail!("unexpected `requires` item {other:?}"),
    }
}

/// Each workflow's name and its entries, in order.
pub fn workflows(root: &Value) -> Result<Vec<(String, Vec<Entry<'_>>)>> {
    let workflows = root
        .get("workflows")
        .and_then(Value::as_mapping)
        .context("the config has no `workflows`")?;
    let mut all = Vec::new();
    for (name, workflow) in workflows {
        let name = name
            .as_str()
            .context("a workflow's name must be a string")?
            .to_string();
        if name == "version" {
            continue; // config 2.0's `workflows: { version: 2 }`
        }
        let jobs = workflow
            .get("jobs")
            .and_then(Value::as_sequence)
            .with_context(|| format!("workflow `{name}` has no `jobs` list"))?;
        all.push((name, jobs.iter().map(entry).collect::<Result<Vec<_>>>()?));
    }
    Ok(all)
}

/// Refuses what the name model can't plan: a `matrix` entry (its instances and its `alias`
/// have names cigen doesn't derive), or one name for different entries, since a pass is
/// recorded by name.
pub(super) fn check_names(workflows: &[(String, Vec<Entry<'_>>)]) -> Result<()> {
    let mut seen: BTreeMap<&str, (&str, &Entry<'_>)> = BTreeMap::new();
    for (workflow, entries) in workflows {
        let mut in_workflow = BTreeSet::new();
        for entry in entries {
            if entry.has("matrix") {
                bail!(
                    "workflow `{workflow}` runs `{}` with `matrix`, which cigen plan doesn't model",
                    entry.job
                );
            }
            if !in_workflow.insert(entry.name.as_str()) {
                bail!("workflow `{workflow}` has two jobs named `{}`", entry.name);
            }
            if let Some((other, earlier)) = seen.get(entry.name.as_str()) {
                if earlier.job != entry.job || earlier.settings != entry.settings {
                    bail!(
                        "workflows `{other}` and `{workflow}` both have a job named `{}`, running different jobs or settings",
                        entry.name
                    );
                }
            } else {
                seen.insert(&entry.name, (workflow, entry));
            }
        }
    }
    Ok(())
}

/// `--after <job>=<a job in its after>`, as `(job, after job)` pairs.
pub fn after_edges(values: &[String]) -> Result<BTreeSet<(String, String)>> {
    edge_set(values, "after", "<job>=<a job in its after>")
}

/// `--restores <job>=<need>`: a need whose `artifacts:` the job restores when the need skips.
pub fn restored_edges(values: &[String]) -> Result<BTreeSet<(String, String)>> {
    edge_set(
        values,
        "restores",
        "<job>=<a need whose artifacts it restores>",
    )
}

fn edge_set(values: &[String], flag: &str, shape: &str) -> Result<BTreeSet<(String, String)>> {
    values
        .iter()
        .map(|pair| {
            let (job, other) = pair
                .split_once('=')
                .filter(|(job, other)| !job.is_empty() && !other.is_empty() && !other.contains('='))
                .with_context(|| format!("`--{flag} {pair}` should be `{shape}`"))?;
            Ok((job.to_string(), other.to_string()))
        })
        .collect()
}
