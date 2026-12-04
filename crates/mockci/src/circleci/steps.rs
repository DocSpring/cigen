//! The built-in steps: `checkout`, `run`, `restore_cache` and `save_cache`, and the
//! continuation orb's commands (`continuation.rs`).

use super::cache::{self, Cache, JobDirs};
use super::continuation;
use super::job::{JobRun, StepResult};
use super::params::Expanded;
use super::template;
use crate::cache::copy_tree;
use crate::yaml::{check_keys, optional_scalar, scalar};
use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value as Yaml};

/// A step's `when:` (`on_success` unless it says otherwise).
pub fn when(step: &Expanded) -> Result<String> {
    if step.kind == "continuation/continue" {
        return continuation::when(&step.body);
    }
    Ok(match &step.body {
        Yaml::Mapping(map) => optional_scalar(map, "when")?,
        _ => None,
    }
    .unwrap_or_else(|| "on_success".into()))
}

pub fn execute(job: &mut JobRun, step: &Expanded, index: usize) -> Result<(String, StepResult)> {
    match step.kind.as_str() {
        "run" => job.run_step(&step.body, index),
        "checkout" => checkout(job, &step.body),
        "restore_cache" => restore_cache(job, &step.body),
        "save_cache" => save_cache(job, &step.body),
        "continuation/continue" => continuation::run_continue(job, &step.body),
        "continuation/finish" => continuation::run_finish(job, &step.body),
        other => bail!("mockci doesn't model step `{other}`"),
    }
}

fn mapping(body: &Yaml, what: &str) -> Result<Mapping> {
    match body {
        Yaml::Null => Ok(Mapping::new()),
        Yaml::Mapping(map) => Ok(map.clone()),
        other => bail!("`{what}` takes a mapping, found {other:?}"),
    }
}

fn checkout(job: &JobRun, body: &Yaml) -> Result<(String, StepResult)> {
    let settings = mapping(body, "checkout")?;
    check_keys(&settings, &["path", "name"], "checkout step")?;
    let target = match optional_scalar(&settings, "path")? {
        Some(path) => job.resolve_dir(&path)?,
        None => job.working_directory.clone(),
    };
    if target.is_dir() && std::fs::read_dir(&target)?.next().is_some() {
        return Ok((
            "Checkout code".into(),
            StepResult::failed(format!(
                "Directory ({}) you are trying to checkout to is not empty and not a git repository",
                target.display()
            )),
        ));
    }
    let repo = job.sim.repo.to_string_lossy().into_owned();
    let target_text = target.to_string_lossy().into_owned();
    crate::git::run(&["clone", "--quiet", &repo, &target_text], &job.sim.repo)?;
    crate::git::run(
        &["checkout", "--quiet", "--detach", job.event.sha()],
        &target,
    )?;
    for (destination, source) in &job.sim.files {
        copy_tree(source, &target.join(destination))?;
    }
    let name = optional_scalar(&settings, "name")?.unwrap_or_else(|| "Checkout code".into());
    Ok((
        name,
        StepResult::ok(format!("checked out {}", job.event.sha())),
    ))
}

fn template_context<'a>(job: &'a JobRun) -> template::Context<'a> {
    template::Context {
        branch: &job.branch,
        revision: job.event.sha(),
        env: &job.env,
        working_directory: &job.working_directory,
        home: &job.home,
        tmp: &job.tmp,
        epoch: job.sim.now,
    }
}

fn cache<'a>(job: &'a JobRun) -> Cache<'a> {
    Cache {
        db: &job.sim.db,
        blobs: &job.sim.cache_dir,
        job_row: job.job_row,
        now: job.sim.now,
        dirs: dirs(job),
    }
}

fn dirs<'a>(job: &'a JobRun) -> JobDirs<'a> {
    JobDirs {
        home: &job.home,
        tmp: &job.tmp,
        working_directory: &job.working_directory,
    }
}

fn restore_cache(job: &JobRun, body: &Yaml) -> Result<(String, StepResult)> {
    let settings = mapping(body, "restore_cache")?;
    check_keys(
        &settings,
        &["key", "keys", "name", "when"],
        "restore_cache step",
    )?;
    let keys = match (settings.get("key"), settings.get("keys")) {
        (Some(key), None) => vec![scalar(key)?],
        (None, Some(Yaml::Sequence(keys))) if !keys.is_empty() => {
            keys.iter().map(scalar).collect::<Result<_>>()?
        }
        _ => bail!("`restore_cache` needs `key` or a non-empty `keys` list, not both"),
    };
    let name = optional_scalar(&settings, "name")?.unwrap_or_else(|| "Restoring cache".into());
    let keys = match cache::render_keys(&keys, &template_context(job)) {
        Ok(keys) => keys,
        Err(error) => return Ok((name, StepResult::failed(format!("{error:#}")))),
    };
    let log = match cache(job).restore(&keys)? {
        Some(key) => format!("Found a cache at {key}"),
        None => format!("No cache is found for keys: {}", keys.join(" ")),
    };
    Ok((name, StepResult::ok(log)))
}

fn save_cache(job: &JobRun, body: &Yaml) -> Result<(String, StepResult)> {
    let settings = mapping(body, "save_cache")?;
    check_keys(
        &settings,
        &["key", "paths", "name", "when"],
        "save_cache step",
    )?;
    let key = optional_scalar(&settings, "key")?.context("`save_cache` needs `key`")?;
    let Some(Yaml::Sequence(paths)) = settings.get("paths") else {
        bail!("`save_cache` needs a `paths` list");
    };
    let paths = paths
        .iter()
        .map(|path| cache::resolve_path(&scalar(path)?, &dirs(job)))
        .collect::<Result<Vec<_>>>()?;
    let name = optional_scalar(&settings, "name")?.unwrap_or_else(|| "Saving cache".into());
    let key = match template::render(&key, &template_context(job)) {
        Ok(key) => key,
        Err(error) => return Ok((name, StepResult::failed(format!("{error:#}")))),
    };
    Ok((name, StepResult::ok(cache(job).save(&key, &paths)?)))
}
