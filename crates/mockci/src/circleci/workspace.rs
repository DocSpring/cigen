//! Workspaces: `persist_to_workspace` adds a layer of files from a job, and
//! `attach_workspace` gives a job the layers of every job upstream of it in the workflow (the
//! jobs it requires, and theirs), oldest first. A job that failed before persisting left none.
//! Two jobs that don't depend on each other may run at the same time, so when both persisted
//! the same file, attaching fails, as on CircleCI.

use super::config::WorkflowJob;
use super::job::{JobRun, StepResult};
use super::paths::really_inside;
use crate::cache::copy_tree;
use crate::yaml::{check_keys, optional_scalar, scalar};
use anyhow::{Context, Result, bail};
use serde_yaml::Value as Yaml;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// A job's workspace layer, as a job downstream of it sees it.
pub struct Layer {
    pub job: String,
    pub dir: PathBuf,
    /// The jobs upstream of `job`: their layers were attached before it ran.
    pub upstream: BTreeSet<String>,
}

/// The jobs `entry` requires, and theirs.
fn upstream_of(ordered: &[&WorkflowJob], entry: &WorkflowJob) -> BTreeSet<String> {
    let mut upstream = BTreeSet::new();
    let mut pending: Vec<&str> = entry.requires.iter().map(|r| r.job.as_str()).collect();
    while let Some(name) = pending.pop() {
        if upstream.insert(name.to_string())
            && let Some(job) = ordered.iter().find(|job| job.name == name)
        {
            pending.extend(job.requires.iter().map(|r| r.job.as_str()));
        }
    }
    upstream
}

/// The layers of the jobs upstream of `entry`, in the order the jobs ran.
pub fn upstream_layers(ordered: &[&WorkflowJob], entry: &WorkflowJob, dir: &Path) -> Vec<Layer> {
    let upstream = upstream_of(ordered, entry);
    ordered
        .iter()
        .filter(|job| upstream.contains(&job.name) && !job.approval)
        .map(|job| Layer {
            job: job.name.clone(),
            dir: dir.join(&job.name),
            upstream: upstream_of(ordered, job),
        })
        .collect()
}

fn settings(body: &Yaml, what: &str, keys: &[&str]) -> Result<serde_yaml::Mapping> {
    let map = body
        .as_mapping()
        .with_context(|| format!("`{what}` takes a mapping, found {body:?}"))?;
    check_keys(map, keys, &format!("{what} step"))?;
    Ok(map.clone())
}

/// A `paths` entry as a path relative to `root` (empty for `.`), and whether it ends in `/`, so
/// that a symlink there would be followed. Anything that could leave `root` is an error.
fn persisted_path(path: &str) -> Result<(String, bool)> {
    let refuse = |why: &str| {
        bail!(
            "mockci runs steps on the host, so it models `persist_to_workspace` paths relative to `root`, {why}; got `{path}`"
        )
    };
    if path.starts_with('/') {
        return refuse("not absolute");
    }
    if path.contains(['*', '?', '[']) {
        return refuse("without globs");
    }
    let follow = path.ends_with('/') || path.ends_with("/.");
    let mut parts = Vec::new();
    for part in path.strip_suffix('/').unwrap_or(path).split('/') {
        match part {
            ".." => return refuse("without `..`"),
            "." => {}
            "" => return refuse("without empty parts such as `//`"),
            part => parts.push(part),
        }
    }
    Ok((parts.join("/"), follow))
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
        let (relative, follow) = persisted_path(&path)?;
        let source = root.join(&relative);
        // Reading through a symlink a step made could copy host files into the workspace. The
        // last part may be a symlink, which is persisted as one, unless the path ends in `/`.
        let checked = if follow || relative.is_empty() {
            source.as_path()
        } else {
            source.parent().context("a persisted path has a parent")?
        };
        if !really_inside(checked, &root) {
            bail!(
                "mockci runs steps on the host, so the persisted path `{path}` must stay inside the job"
            );
        }
        if source.symlink_metadata().is_err() {
            return Ok((
                "Persisting to Workspace".into(),
                StepResult::failed(format!(
                    "The specified paths did not match any files in {}",
                    root.display()
                )),
            ));
        }
        std::fs::create_dir_all(&job.workspace)?;
        copy_tree(&source, &job.workspace.join(&relative), &job.workspace)?;
        log.push_str(&format!("persisted {path}\n"));
    }
    let name = optional_scalar(&map, "name")?.unwrap_or_else(|| "Persisting to Workspace".into());
    Ok((name, StepResult::ok(log)))
}

/// The files that two layers both hold when neither job is upstream of the other, with the jobs.
fn concurrent_files(layers: &[&Layer]) -> Result<Vec<(String, String, String)>> {
    let mut writers: BTreeMap<String, Vec<&Layer>> = BTreeMap::new();
    for layer in layers {
        for entry in walkdir::WalkDir::new(&layer.dir).min_depth(1) {
            let entry = entry?;
            if !entry.file_type().is_dir() {
                let file = entry.path().strip_prefix(&layer.dir)?;
                writers
                    .entry(file.to_string_lossy().into_owned())
                    .or_default()
                    .push(layer);
            }
        }
    }
    let mut clashes = Vec::new();
    for (file, jobs) in writers {
        for (index, a) in jobs.iter().enumerate() {
            for b in &jobs[index + 1..] {
                if !a.upstream.contains(&b.job) && !b.upstream.contains(&a.job) {
                    clashes.push((file.clone(), a.job.clone(), b.job.clone()));
                }
            }
        }
    }
    Ok(clashes)
}

pub fn attach(job: &JobRun, body: &Yaml) -> Result<(String, StepResult)> {
    let map = settings(body, "attach_workspace", &["at", "name", "when"])?;
    let at = optional_scalar(&map, "at")?.context("`attach_workspace` needs `at`")?;
    let at = job.dirs().resolve(&at, "the workspace destination")?;
    let name = optional_scalar(&map, "name")?.unwrap_or_else(|| "Attaching Workspace".into());
    let layers: Vec<&Layer> = job
        .upstream
        .iter()
        .filter(|layer| layer.dir.is_dir())
        .collect();
    let clashes = concurrent_files(&layers)?;
    if !clashes.is_empty() {
        let list: String = clashes
            .iter()
            .map(|(file, a, b)| format!("  - {file} (from `{a}` and `{b}`)\n"))
            .collect();
        return Ok((
            name,
            StepResult::failed(format!(
                "Concurrent upstream jobs persisted the same file(s) into the workspace:\n{list}"
            )),
        ));
    }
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
    for layer in layers {
        copy_tree(&layer.dir, &at, root)?;
        log.push_str(&format!("attached the layer from {}\n", layer.job));
    }
    Ok((name, StepResult::ok(log)))
}
