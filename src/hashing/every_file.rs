//! A warning for a job one of whose steps makes it hash every file in the project (#917): a
//! trusted or set-aside step that sources a script or runs `eval` (#903), or that names the
//! project's root as a directory. The job then reruns whenever any file changes, and so does
//! every job whose hash takes its own in (`needs`, `after`), so one line early in a workflow can
//! turn off skipping for most of it. Hashing doesn't change: the warning says where and why.

use super::floating::{ReplayChannels, Source, with_source};
use crate::schema::CigenConfig;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;

/// The warning's code, stable for `--format json`.
pub const CODE: &str = "step_hashes_every_file";

/// The pattern that matches every tracked file.
const EVERY_FILE: &str = "**";

/// One warning per job (a matrix job once, by its config id) whose steps add `**` to its
/// inputs, in job order, naming the step, why, and how many jobs depend on it. A job cigen
/// can't derive inputs for is left to the error that says so.
pub fn warnings(config: &CigenConfig, root: &Path) -> Vec<String> {
    let dependents = dependents(config);
    let mut warned = BTreeSet::new();
    let mut out = Vec::new();
    for (job_id, job) in &config.jobs {
        let id = job.config_id.clone().unwrap_or_else(|| job_id.clone());
        if job.inputs.is_empty() || warned.contains(&id) {
            continue;
        }
        // Pins resolve to a fixed value: no network.
        let source = Source::Fixed {
            channels: Rc::new(ReplayChannels::default()),
        };
        let derived = with_source(source, || crate::inputs::derive(config, job_id, root));
        let Ok(derived) = derived else {
            continue;
        };
        let Some(from) = derived.step_patterns.get(EVERY_FILE) else {
            continue;
        };
        warned.insert(id.clone());
        let step = from.step.as_deref().unwrap_or("a step");
        let count = dependents.get(&id).map_or(0, BTreeSet::len);
        let cascade = match count {
            0 => String::new(),
            1 => ", and so does the job that depends on it".to_string(),
            n => format!(
                ", and so do the {n} jobs that depend on it (directly or through other jobs)"
            ),
        };
        out.push(format!(
            "{step} of job `{id}` makes the job hash every file in the project ({}), so the job reruns \
             whenever any file changes{cascade}. To let it skip: {}",
            from.reason,
            fix(from.reason)
        ));
    }
    out
}

/// What to change for a step that adds `**` for `reason`.
fn fix(reason: &str) -> &'static str {
    if reason.contains("sources a script") {
        "set what the script sets with `env:`, or run it as a program (`sh scripts/env.sh`) so \
         cigen hashes it alone"
    } else if reason.contains("directory") {
        "name the files or folders the step reads in place of the project's root (`.`)"
    } else {
        "list the files the step reads in its job's `inputs` and name them in the step"
    }
}

/// Each job (by config id) with the jobs whose hash takes its hash in, directly or through
/// other jobs (`needs`, `after`; [`super::never_skips::needed_jobs`]).
fn dependents(config: &CigenConfig) -> BTreeMap<String, BTreeSet<String>> {
    let config_id = |id: &str| {
        (config.jobs.get(id))
            .and_then(|job| job.config_id.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let mut direct: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (job, needs) in super::never_skips::needed_jobs(config) {
        for need in needs {
            direct
                .entry(config_id(&need))
                .or_default()
                .insert(config_id(&job));
        }
    }
    let mut out = BTreeMap::new();
    for start in direct.keys() {
        let mut seen = BTreeSet::new();
        let mut queue: Vec<&String> = direct[start].iter().collect();
        while let Some(job) = queue.pop() {
            if job != start && seen.insert(job.clone()) {
                queue.extend(direct.get(job).into_iter().flatten());
            }
        }
        out.insert(start.clone(), seen);
    }
    out
}
