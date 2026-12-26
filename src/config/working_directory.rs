//! A default `working_directory` for every CircleCI job: set in the project's `circleci:` block,
//! overridden in a workflow's `circleci:` block, and in a job's own (the same order as
//! `strict_inputs`). The default is written into each job's `circleci:` block (and each placed
//! form's) before anything reads it, so where cigen places a job's inputs (`~/x` under its
//! working directory) and the directory CircleCI runs the job in can't drift apart. The project's
//! and workflows' blocks lose the key: CircleCI takes it only on a job.

use super::{ConfigError, ErrorCode};
use crate::schema::CigenConfig;
use serde_yaml::{Mapping, Value};

const KEY: &str = "working_directory";

/// Each job's `working_directory` filled in from its workflow's default, else the project's.
pub(super) fn resolve(config: &mut CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let project = take(config.circleci.as_mut(), &["circleci"], &mut errors);
    let mut workflows = std::collections::BTreeMap::new();
    for (name, workflow) in &mut config.workflows {
        let at = ["workflows", name.as_str(), "circleci"];
        if let Some(dir) = take(workflow.circleci.as_mut(), &at, &mut errors) {
            workflows.insert(name.clone(), dir);
        }
    }
    for job in config.jobs.values_mut() {
        let default = (job.workflow.as_ref())
            .and_then(|name| workflows.get(name))
            .or(project.as_ref());
        let Some(default) = default else {
            continue;
        };
        fill(job.circleci.get_or_insert_with(Mapping::new), default);
        for form in job.placements.values_mut() {
            if let Some(circleci) = &mut form.circleci {
                fill(circleci, default);
            }
        }
    }
    errors
}

/// `block`'s `working_directory`, taken out of it, when it's a string.
fn take(block: Option<&mut Mapping>, at: &[&str], errors: &mut Vec<ConfigError>) -> Option<String> {
    let value = block?.remove(KEY)?;
    match value {
        Value::String(dir) if !dir.trim().is_empty() => Some(dir),
        _ => {
            let mut path = at.to_vec();
            path.push(KEY);
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidValue,
                    "`working_directory` must be a directory, such as `~/repo`".to_string(),
                )
                .at(&path)
                .suggest(
                    "Give the directory CircleCI checks the project out to and runs each job in.",
                ),
            );
            None
        }
    }
}

fn fill(block: &mut Mapping, default: &str) {
    if !block.contains_key(KEY) {
        block.insert(KEY.into(), default.into());
    }
}
