//! The variables a job's steps run with, as its config writes them, for modules that read them
//! (the `go` module's `GOWORK`), and the values a module resolved that way, which the inputs'
//! wrapper rules then accept (`crate::inputs`' `env_vars`).
use crate::schema::{CigenConfig, Job};
use serde_yaml::{Mapping, Value};

/// The variables `job` sets for every step it runs: the top-level, workflow and job `github:`
/// blocks' `env:` and the job's own `env:`, as written. A value that isn't text (a number in a
/// `github:` block) is left out. A step's own `env:` isn't read: the job's other steps, and a
/// module's own, run without it (#483's fourth review), so the inputs' wrapper rules judge it,
/// and accept it only where it sets what this resolves.
pub fn job_env<'a>(config: &'a CigenConfig, job: &'a Job) -> Vec<(&'a str, &'a str)> {
    let workflow = job
        .workflow
        .as_ref()
        .and_then(|name| config.workflows.get(name));
    let blocks = [
        config.github.as_ref(),
        workflow.and_then(|workflow| workflow.github.as_ref()),
        job.github.as_ref(),
    ];
    let mut env: Vec<(&str, &str)> = blocks
        .into_iter()
        .flatten()
        .flat_map(|block| mapping_env(block.get("env")))
        .collect();
    env.extend(
        job.env
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str())),
    );
    env
}

/// The text variables of an `env:` mapping.
fn mapping_env(env: Option<&Value>) -> Vec<(&str, &str)> {
    env.and_then(Value::as_mapping)
        .map(Mapping::iter)
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| Some((name.as_str()?, value.as_str()?)))
        .collect()
}

/// The variables in `job`'s `env:` blocks ([`job_env`]) that one of its modules resolved and
/// hashes what they name: `GOWORK`, when the job lists the `go` module and its value is one
/// the module takes. Set anywhere else, or to anything else, such a variable makes the job run.
pub fn resolved_env<'a>(config: &'a CigenConfig, job: &'a Job) -> Vec<(&'a str, &'a str)> {
    if !job
        .modules
        .iter()
        .any(|module| module.name == super::go::SPEC.name)
    {
        return Vec::new();
    }
    super::go::resolved_env(&job_env(config, job))
}
