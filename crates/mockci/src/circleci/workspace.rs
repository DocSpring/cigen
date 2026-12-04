//! Workspaces: `persist_to_workspace` adds a layer of files from a job, and
//! `attach_workspace` gives a job the layers of every job upstream of it in the workflow (the
//! jobs it requires, and theirs), oldest first. A job that failed before persisting left none.

use super::config::WorkflowJob;
use super::job::{JobRun, StepResult};
use crate::cache::copy_tree;
use crate::yaml::{check_keys, optional_scalar, scalar};
use anyhow::{Context, Result, bail};
use serde_yaml::Value as Yaml;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The layer directories of the jobs upstream of `entry`, in the order the jobs ran.
pub fn upstream_layers(ordered: &[&WorkflowJob], entry: &WorkflowJob, dir: &Path) -> Vec<PathBuf> {
    let mut upstream = BTreeSet::new();
    let mut pending: Vec<&str> = entry.requires.iter().map(|r| r.job.as_str()).collect();
    while let Some(name) = pending.pop() {
        if upstream.insert(name.to_string())
            && let Some(job) = ordered.iter().find(|job| job.name == name)
        {
            pending.extend(job.requires.iter().map(|r| r.job.as_str()));
        }
    }
    ordered
        .iter()
        .filter(|job| upstream.contains(&job.name))
        .map(|job| dir.join(&job.name))
        .collect()
}

fn settings(body: &Yaml, what: &str, keys: &[&str]) -> Result<serde_yaml::Mapping> {
    let map = body
        .as_mapping()
        .with_context(|| format!("`{what}` takes a mapping, found {body:?}"))?;
    check_keys(map, keys, &format!("{what} step"))?;
    Ok(map.clone())
}

pub fn persist(job: &JobRun, body: &Yaml) -> Result<(String, StepResult)> {
    let map = settings(
        body,
        "persist_to_workspace",
        &["root", "paths", "name", "when"],
    )?;
    let root = optional_scalar(&map, "root")?.context("`persist_to_workspace` needs `root`")?;
    let root = job.dirs().resolve(&root, "the workspace root")?;
    let Some(Yaml::Sequence(paths)) = map.get("paths") else {
        bail!("`persist_to_workspace` needs a `paths` list");
    };
    let mut log = String::new();
    for path in paths {
        let path = scalar(path)?;
        if path.starts_with('/')
            || path.split('/').any(|p| p == "..")
            || path.contains(['*', '?', '['])
        {
            bail!(
                "mockci models `persist_to_workspace` paths relative to `root`, without `..` or globs, got `{path}`"
            );
        }
        let relative = path.trim_start_matches("./").trim_end_matches("/.");
        let relative = if relative == "." { "" } else { relative };
        let source = root.join(relative);
        if !source.exists() {
            return Ok((
                "Persisting to Workspace".into(),
                StepResult::failed(format!(
                    "The specified paths did not match any files in {}",
                    root.display()
                )),
            ));
        }
        std::fs::create_dir_all(&job.workspace)?;
        copy_tree(&source, &job.workspace.join(relative), &job.workspace)?;
        log.push_str(&format!("persisted {path}\n"));
    }
    let name = optional_scalar(&map, "name")?.unwrap_or_else(|| "Persisting to Workspace".into());
    Ok((name, StepResult::ok(log)))
}

pub fn attach(job: &JobRun, body: &Yaml) -> Result<(String, StepResult)> {
    let map = settings(body, "attach_workspace", &["at", "name", "when"])?;
    let at = optional_scalar(&map, "at")?.context("`attach_workspace` needs `at`")?;
    let at = job.dirs().resolve(&at, "the workspace destination")?;
    std::fs::create_dir_all(&at)?;
    // A layer's symlinks attach as symlinks, and nothing is written through one to outside
    // the job's home or /tmp, whichever holds `at`.
    let dirs = job.dirs();
    let root = if at.starts_with(dirs.tmp) {
        dirs.tmp
    } else {
        dirs.home
    };
    let mut log = String::new();
    for layer in job.upstream.iter().filter(|layer| layer.is_dir()) {
        copy_tree(layer, &at, root)?;
        log.push_str(&format!(
            "attached the layer from {}\n",
            layer.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    let name = optional_scalar(&map, "name")?.unwrap_or_else(|| "Attaching Workspace".into());
    Ok((name, StepResult::ok(log)))
}
