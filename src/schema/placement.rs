//! Where a job's modules put their steps: a `- modules: [ruby]` (or `- modules: all`) step in
//! the job's own `steps:` puts those modules' steps there, so a job can run steps of its own
//! first (installing a native library before `bundle install`). Modules no marker names keep
//! their place before the job's steps. The checks here run with the config's others, so
//! `cigen validate`, `generate` and `hash` all refuse a marker that can't be placed.

use super::{CigenConfig, Job, Step};
use crate::config::{ConfigError, ErrorCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The modules a `- modules:` step places: every module the job lists, or the ones named.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum ModulePlacement {
    /// `all`: every module the job lists
    All(AllModules),
    /// The modules to place here, by name
    Names(Vec<String>),
}

/// The word `all`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum AllModules {
    All,
}

impl ModulePlacement {
    /// Whether this marker places the module called `name`.
    pub fn places(&self, name: &str) -> bool {
        match self {
            ModulePlacement::All(_) => true,
            ModulePlacement::Names(names) => names.iter().any(|placed| placed == name),
        }
    }
}

/// For each module name the job lists, the index of the step that places it; a name no marker
/// places is absent (its steps go first).
pub fn placements(job: &Job) -> BTreeMap<&str, usize> {
    let mut placed = BTreeMap::new();
    for (index, step) in job.steps.iter().enumerate() {
        if let Step::Modules { modules } = step {
            for module in &job.modules {
                if modules.places(&module.name) {
                    placed.entry(module.name.as_str()).or_insert(index);
                }
            }
        }
    }
    placed
}

/// Every problem with the config's `- modules:` steps.
pub fn validate(config: &CigenConfig) -> Vec<ConfigError> {
    // A command's `- modules:` steps are in its jobs by now (`config::inline_commands`).
    let mut errors = Vec::new();
    for (job_id, job) in &config.jobs {
        validate_job(job_id, job, &mut errors);
    }
    errors
}

fn validate_job(job_id: &str, job: &Job, errors: &mut Vec<ConfigError>) {
    let workflow = job.workflow.as_deref().unwrap_or_default();
    let listed: Vec<&str> = job
        .modules
        .iter()
        .map(|module| module.name.as_str())
        .collect();
    let mut placed: BTreeMap<&str, usize> = BTreeMap::new();
    for (index, step) in job.steps.iter().enumerate() {
        let Step::Modules { modules } = step else {
            continue;
        };
        // A step a command put in is shown at the job's step that called the command.
        let (call, through) = source(job, index);
        let index_text = call.to_string();
        let (by, this_step) = match through {
            Some(command) => (
                format!(" (through command `{command}`)"),
                format!("command `{command}`'s `- modules:` step"),
            ),
            None => (String::new(), "this step".to_string()),
        };
        let at = [
            "workflows",
            workflow,
            "jobs",
            job_id,
            "steps",
            index_text.as_str(),
        ];
        let error = |message: String, fix: String| {
            ConfigError::new(ErrorCode::ModulePlacement, message)
                .at(&at)
                .suggest(fix)
        };
        if listed.is_empty() {
            errors.push(error(
                format!("job `{job_id}` has a `- modules:` step but lists no modules"),
                "Remove the step, or list the modules under the job's `modules:`.".to_string(),
            ));
            continue;
        }
        let names: Vec<&str> = match modules {
            ModulePlacement::All(_) => listed.clone(),
            ModulePlacement::Names(names) => names.iter().map(String::as_str).collect(),
        };
        if names.is_empty() {
            errors.push(error(
                format!("job `{job_id}` has a `- modules:` step{by} that names no module"),
                "Name the modules to place here (`- modules: [ruby]`), or `- modules: all`."
                    .to_string(),
            ));
        }
        for name in names {
            if !listed.contains(&name) {
                errors.push(error(
                    format!("job `{job_id}` places module `{name}`{by}, which it doesn't list"),
                    format!("List `{name}` under the job's `modules:`, or take it out of {this_step}. Its modules: {}.", listed.join(", ")),
                ));
            } else if let Some(other) = placed.insert(name, index) {
                errors.push(error(
                    format!(
                        "job `{job_id}` places module `{name}` twice: {}, and {}",
                        described(job, other),
                        described(job, index)
                    ),
                    format!("Place `{name}` with one `- modules:` step."),
                ));
            }
        }
    }
    // A module's steps can't run before the steps of a module it needs: an unplaced module
    // runs first, so one it needs mustn't be placed later.
    let position = |name: &str| placed.get(name).map_or(0, |index| index + 1);
    for module in &job.modules {
        let Ok(spec) = crate::modules::spec(&module.name) else {
            continue;
        };
        for required in spec.requires {
            if listed.contains(required) && position(required) > position(&module.name) {
                let place = match placed.get(module.name.as_str()) {
                    Some(index) => described(job, *index),
                    None => "before the job's steps (no `- modules:` step places it)".to_string(),
                };
                errors.push(
                    ConfigError::new(
                        ErrorCode::ModulePlacement,
                        format!(
                            "job `{job_id}` runs module `{}` {place}, before `{required}`, which it needs",
                            module.name
                        ),
                    )
                    .at(&["workflows", workflow, "jobs", job_id, "steps"])
                    .suggest(format!(
                        "Place `{}` with `{required}` or after it.",
                        module.name
                    )),
                );
            }
        }
    }
}

/// The job's step that `index` (in the steps as expanded) came from, and the command that put
/// it in, if one did.
fn source(job: &Job, index: usize) -> (usize, Option<&str>) {
    match job.step_sources.get(index) {
        Some((call, command)) => (*call, command.as_deref()),
        None => (index, None),
    }
}

/// `at step 1`, or `at step 0 (through command `setup`)`.
fn described(job: &Job, index: usize) -> String {
    match source(job, index) {
        (call, Some(command)) => format!("at step {call} (through command `{command}`)"),
        (call, None) => format!("at step {call}"),
    }
}

#[cfg(test)]
mod tests;
