//! CircleCI jobs on a Windows executor get no skip flow (#300). CircleCI hashes every job in its
//! Linux setup job, which checks out LF text, while a Windows job checks out CRLF text
//! (`core.autocrlf`): a change that only changes line endings there (a `.gitattributes` `eol`
//! rule) wouldn't change the hash, so the job would skip while what it builds changed. And the
//! generated skip steps are POSIX shell, while a Windows executor's default shell is PowerShell.
//! A skip there would need the hash taken on the Windows machine, as GitHub's in-job flow does.

use super::{AlwaysRuns, SkipFlows};
use crate::schema::{CigenConfig, Job};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// The warning's code, stable for `--format json`.
pub const CODE: &str = "circleci_windows_executor";

/// The orb CircleCI publishes for its Windows executors.
const WINDOWS_ORB: &str = "circleci/windows@";

/// Whether `job` may run on a CircleCI Windows executor, as its `circleci:` block says: a
/// `windows.*` resource class, a `machine` image for Windows, or an executor that is one (from
/// the `circleci/windows` orb, or one of the config's `executors:` that says so). A value cigen
/// can't know (a pipeline parameter, `<< … >>`, in any of them) counts as Windows, since the
/// setup job would drop a skipped job from the pipeline whatever it runs on. Another orb's
/// executor and a self-hosted runner's resource class (`namespace/name`) count as not Windows,
/// so every self-hosted job doesn't lose its skip flow (a limit in the docs).
pub fn on_circleci_windows(config: &CigenConfig, job: &Job) -> bool {
    job.circleci
        .as_ref()
        .is_some_and(|block| says_windows(config, block, true))
}

/// Whether an executor's keys (a job's `circleci:` block, or an entry of `executors:`) say
/// Windows. `follow` lets a job's `executor:` name one of the config's executors.
fn says_windows(config: &CigenConfig, keys: &Mapping, follow: bool) -> bool {
    let text = |key: &str| keys.get(key).and_then(Value::as_str).map(str::to_lowercase);
    let class = text("resource_class");
    if class.is_some_and(|class| class.starts_with("windows.") || unknown(&class)) {
        return true;
    }
    let machine_image = match keys.get("machine") {
        Some(Value::Mapping(machine)) => machine.get("image").and_then(Value::as_str),
        Some(Value::String(machine)) => Some(machine.as_str()),
        _ => None,
    };
    if machine_image.is_some_and(|image| image.to_lowercase().contains("windows") || unknown(image))
    {
        return true;
    }
    let executor = match keys.get("executor") {
        Some(Value::String(name)) => Some(name.as_str()),
        Some(Value::Mapping(executor)) => executor.get("name").and_then(Value::as_str),
        _ => None,
    };
    executor.is_some_and(|name| unknown(name) || (follow && names_windows_executor(config, name)))
}

/// Whether a value is a pipeline parameter (`<< pipeline.parameters.x >>`, `<< parameters.x >>`)
/// that cigen can't resolve, in whole or in part.
fn unknown(value: &str) -> bool {
    value.contains("<<")
}

/// Whether an executor name is a Windows one: `<alias>/<executor>` from the `circleci/windows`
/// orb, or one of the config's `executors:` whose keys say Windows.
fn names_windows_executor(config: &CigenConfig, name: &str) -> bool {
    let top = |key: &str| {
        config
            .circleci
            .as_ref()
            .and_then(|block| block.get(key))
            .and_then(Value::as_mapping)
    };
    if let Some((alias, _)) = name.split_once('/') {
        return top("orbs")
            .and_then(|orbs| orbs.get(alias))
            .and_then(Value::as_str)
            .is_some_and(|orb| orb.trim().to_lowercase().starts_with(WINDOWS_ORB));
    }
    top("executors")
        .and_then(|executors| executors.get(name))
        .and_then(Value::as_mapping)
        .is_some_and(|executor| says_windows(config, executor, false))
}

/// Warns once for each CircleCI job with `inputs` on a Windows executor (a matrix job once, not
/// per instance), with how many jobs with `inputs` that need it, directly or not, can't skip
/// either. `config` is the config as the core expands it (one job per matrix instance).
pub fn warn_circleci_windows(config: &CigenConfig) {
    for (job, dependents) in circleci_windows_jobs(config) {
        let behind = match dependents {
            0 => String::new(),
            1 => ", nor can the job with `inputs` that needs it".to_string(),
            n => format!(", nor can the {n} jobs with `inputs` that need it"),
        };
        let message = format!(
            "job `{job}` runs on a CircleCI Windows executor, so it can't skip{behind}: CircleCI hashes jobs on Linux, where the checkout has LF text, while a Windows checkout has CRLF, so a line-ending change wouldn't rerun it"
        );
        crate::report::warn(CODE, message.clone(), format!("warning: {message}"));
    }
}

/// Each CircleCI job with `inputs` on a Windows executor (by config id), with how many jobs with
/// `inputs` need it, directly or through other jobs (each matrix instance counted).
pub fn circleci_windows_jobs(config: &CigenConfig) -> BTreeMap<String, usize> {
    let flows = SkipFlows::new(config);
    let config_id = |id: &str| {
        config
            .jobs
            .get(id)
            .and_then(|job| job.config_id.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for (id, job) in &config.jobs {
        if job.inputs.is_empty() || flows.of(id, "circleci") != Err(AlwaysRuns::CircleciWindows) {
            continue;
        }
        let dependents = config
            .jobs
            .iter()
            .filter(|(other, job)| !job.inputs.is_empty() && flows.waits_for(other, id))
            .count();
        let count = found.entry(config_id(id)).or_default();
        *count = (*count).max(dependents);
    }
    found
}

#[cfg(test)]
#[path = "circleci_windows_tests.rs"]
mod tests;
