//! `cigen plan --circleci-continue`: the config to continue a CircleCI pipeline with, without
//! the jobs whose passes were found. A job is left out only if every job that requires it is
//! left out too (a job that runs may need what an upstream job produces). `cigen_gate` always
//! stays, requiring only the jobs that remain.

use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The job that stands for the whole workflow in required checks.
pub const GATE: &str = "cigen_gate";
/// The gate's variable listing the jobs it checks, space-separated.
pub const GATE_JOBS: &str = "CIGEN_GATE_JOBS";

/// Writes `main` without the passed jobs to `output`. If it can't plan, it writes `main`
/// unchanged, so every job runs.
pub fn continue_config(main: &Path, passed_dir: &Path, output: &Path) -> Result<()> {
    let original =
        std::fs::read_to_string(main).with_context(|| format!("reading {}", main.display()))?;
    let passed = passed_jobs(passed_dir);
    let planned = match plan(&original, &passed) {
        Ok((text, skipped)) => {
            if skipped.is_empty() {
                println!("cigen plan: every job runs");
            } else {
                let names: Vec<_> = skipped.into_iter().collect();
                println!("cigen plan: skipping {} (passed)", names.join(", "));
            }
            text
        }
        Err(error) => {
            eprintln!(
                "warning: cigen plan can't plan {}, so every job runs: {error:#}",
                main.display()
            );
            original
        }
    };
    std::fs::write(output, planned).with_context(|| format!("writing {}", output.display()))
}

/// The jobs with a file in `dir`. A missing directory means none passed.
fn passed_jobs(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

fn key(name: &str) -> Value {
    Value::String(name.to_string())
}

/// A workflow job entry's name and its settings, if any.
fn entry_parts(entry: &Value) -> Result<(String, Option<&Mapping>)> {
    match entry {
        Value::String(name) => Ok((name.clone(), None)),
        Value::Mapping(single) if single.len() == 1 => {
            let (job, settings) = single.iter().next().expect("one entry");
            let job = job
                .as_str()
                .context("a workflow job's name must be a string")?;
            let settings = settings.as_mapping();
            let name = settings
                .and_then(|s| s.get(key("name")))
                .and_then(Value::as_str)
                .unwrap_or(job);
            Ok((name.to_string(), settings))
        }
        other => bail!("unexpected workflow job entry {other:?}"),
    }
}

/// The job a `requires` item names: `build`, or `build: <statuses>`.
fn required_name(item: &Value) -> Result<String> {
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

fn requires_of(settings: Option<&Mapping>) -> Result<Vec<String>> {
    match settings.and_then(|s| s.get(key("requires"))) {
        None => Ok(Vec::new()),
        Some(Value::Sequence(items)) => items.iter().map(required_name).collect(),
        Some(other) => bail!("`requires` must be a list, found {other:?}"),
    }
}

/// The planned config and the jobs it leaves out.
pub fn plan(text: &str, passed: &BTreeSet<String>) -> Result<(String, BTreeSet<String>)> {
    let mut root: Value = serde_yaml::from_str(text).context("parsing the config")?;
    let workflows = root
        .get("workflows")
        .and_then(Value::as_mapping)
        .context("the config has no `workflows`")?;

    // Who requires whom, across every workflow; the gate requires everything, so it doesn't count.
    let mut names = BTreeSet::new();
    let mut dependents: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (_, workflow) in workflows {
        let jobs = workflow
            .get("jobs")
            .and_then(Value::as_sequence)
            .context("a workflow has no `jobs` list")?;
        for entry in jobs {
            let (name, settings) = entry_parts(entry)?;
            if name == GATE {
                continue;
            }
            for required in requires_of(settings)? {
                dependents.entry(required).or_default().insert(name.clone());
            }
            names.insert(name);
        }
    }
    let mut skipped: BTreeSet<String> = names.intersection(passed).cloned().collect();
    loop {
        let blocked: Vec<String> = skipped
            .iter()
            .filter(|job| {
                dependents
                    .get(*job)
                    .is_some_and(|deps| deps.iter().any(|dep| !skipped.contains(dep)))
            })
            .cloned()
            .collect();
        if blocked.is_empty() {
            break;
        }
        for job in blocked {
            skipped.remove(&job);
        }
    }

    if skipped.is_empty() {
        return Ok((text.to_string(), skipped));
    }
    rewrite_workflows(&mut root, &skipped)?;
    trim_gate_jobs(&mut root, &skipped);
    Ok((serde_yaml::to_string(&root)?, skipped))
}

fn rewrite_workflows(root: &mut Value, skipped: &BTreeSet<String>) -> Result<()> {
    let workflows = root
        .get_mut("workflows")
        .and_then(Value::as_mapping_mut)
        .expect("checked in plan");
    for (name, workflow) in workflows.iter_mut() {
        let jobs = workflow
            .get_mut("jobs")
            .and_then(Value::as_sequence_mut)
            .expect("checked in plan");
        let mut kept = Vec::new();
        for entry in jobs.drain(..) {
            let (job_name, _) = entry_parts(&entry)?;
            if skipped.contains(&job_name) {
                continue;
            }
            kept.push(without_skipped_requires(entry, skipped)?);
        }
        if kept.is_empty() {
            bail!("workflow {name:?} would have no jobs left");
        }
        *jobs = kept;
    }
    Ok(())
}

/// `entry` with the skipped jobs taken out of its `requires`.
fn without_skipped_requires(mut entry: Value, skipped: &BTreeSet<String>) -> Result<Value> {
    let Value::Mapping(single) = &mut entry else {
        return Ok(entry);
    };
    let Some(Value::Mapping(settings)) = single.values_mut().next() else {
        return Ok(entry);
    };
    if let Some(Value::Sequence(items)) = settings.get_mut(key("requires")) {
        let mut kept = Vec::new();
        for item in items.drain(..) {
            if !skipped.contains(&required_name(&item)?) {
                kept.push(item);
            }
        }
        if kept.is_empty() {
            settings.remove(key("requires"));
        } else {
            *items = kept;
        }
    }
    Ok(entry)
}

/// Takes the skipped jobs out of the gate's list of jobs to check.
fn trim_gate_jobs(root: &mut Value, skipped: &BTreeSet<String>) {
    let Some(Value::String(list)) = root
        .get_mut("jobs")
        .and_then(|jobs| jobs.get_mut(GATE))
        .and_then(|gate| gate.get_mut("environment"))
        .and_then(|env| env.get_mut(GATE_JOBS))
    else {
        return;
    };
    *list = list
        .split_whitespace()
        .filter(|job| !skipped.contains(*job))
        .collect::<Vec<_>>()
        .join(" ");
}
