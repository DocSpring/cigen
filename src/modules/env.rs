//! The variables a job's steps run with, as its config writes them, for modules that read them
//! (the `go` module's `GOWORK`), and the values a module resolved that way, which the inputs'
//! wrapper rules then accept (`crate::inputs`' `env_vars`).
use crate::schema::{CigenConfig, Job, RunCommand, Step};
use serde_yaml::{Mapping, Value};

/// The variables `job` sets in every `env:` block its steps run with: the top-level, workflow
/// and job `github:` blocks' (GitHub sets those for every step), the job's own `env:`, then each
/// of its steps', as written. A value that isn't text (a number in a `github:` block) is left
/// out. Commands the job calls keep their own steps, which aren't read.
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
    for step in &job.steps {
        match step {
            Step::Run(step) => {
                let options = match &step.run {
                    RunCommand::Options(options) => Some(&options.env),
                    RunCommand::Command(_) => None,
                };
                for vars in std::iter::once(&step.env).chain(options) {
                    env.extend(
                        vars.iter()
                            .map(|(name, value)| (name.as_str(), value.as_str())),
                    );
                }
            }
            Step::Uses(step) => env.extend(mapping_env(step.extra.get("env"))),
            Step::Custom(step) => env.extend(mapping_env(step.get("env"))),
            _ => {}
        }
    }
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
