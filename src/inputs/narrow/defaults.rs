//! A job's default shell and working directory for its run steps, from the provider blocks:
//! GitHub's `defaults.run` (job, then workflow, then top level) and a CircleCI job's `shell`.
use crate::schema::{CigenConfig, Job};
use serde_yaml::{Mapping, Value};

pub struct Defaults {
    /// Every default shell a provider gives the job's steps.
    pub shell: Vec<String>,
    /// The default working directory, as written.
    pub dir: Option<String>,
}

pub fn for_job(config: &CigenConfig, job: &Job) -> Defaults {
    let workflow = job
        .workflow
        .as_ref()
        .and_then(|name| config.workflows.get(name))
        .and_then(|workflow| workflow.github.as_ref());
    let github = [job.github.as_ref(), workflow, config.github.as_ref()];
    let run_default = |key: &str| {
        github
            .iter()
            .flatten()
            .find_map(|block| block_value(block, &["defaults", "run", key]))
            .map(text)
    };
    let mut shell: Vec<String> = run_default("shell").into_iter().collect();
    if let Some(circleci) = job
        .circleci
        .as_ref()
        .and_then(|b| block_value(b, &["shell"]))
    {
        shell.push(text(circleci));
    }
    Defaults {
        shell,
        dir: run_default("working-directory"),
    }
}

fn block_value<'a>(block: &'a Mapping, path: &[&str]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    let value = block.get(*first)?;
    if rest.is_empty() {
        return Some(value);
    }
    block_value(value.as_mapping()?, rest)
}

fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => serde_yaml::to_string(other)
            .unwrap_or_default()
            .trim()
            .to_string(),
    }
}
