//! A job's default shell and working directory for its run steps, from the provider blocks:
//! GitHub's `defaults.run` (job, then workflow, then top level) and a CircleCI job's `shell`,
//! and whether it runs somewhere whose steps cigen can't read (a Windows runner).
//!
//! A CircleCI job's `working_directory` needs nothing: the checkout goes there, so the job's
//! commands start in the project root either way.
use crate::schema::{CigenConfig, Job};
use serde_yaml::{Mapping, Value};

pub struct Defaults {
    /// Every default shell a provider gives the job's steps.
    pub shell: Vec<String>,
    /// The default working directory, as written.
    pub dir: Option<String>,
    /// Why cigen can't read the job's steps at all, if it can't.
    pub unreadable_runner: Option<String>,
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
        unreadable_runner: unreadable_runner(job),
    }
}

/// Windows runners run steps in PowerShell by default, and a runner chosen by an expression
/// (a matrix of operating systems) could be one.
fn unreadable_runner(job: &Job) -> Option<String> {
    let runs_on = job
        .github
        .as_ref()
        .and_then(|block| block_value(block, &["runs-on"]))
        .map_or_else(|| job.image.clone(), text);
    let circleci = job
        .circleci
        .as_ref()
        .map(|block| text(&Value::Mapping(block.clone())))
        .unwrap_or_default();
    let circleci = circleci.to_lowercase();
    if runs_on.to_lowercase().contains("windows")
        || circleci.contains("windows")
        || circleci.contains("win/")
    {
        Some(format!(
            "a Windows runner (`{}`), whose steps run in PowerShell",
            runs_on.trim()
        ))
    } else if runs_on.contains("${{") {
        Some(format!(
            "a runner chosen by an expression (`{}`), which could be Windows",
            runs_on.trim()
        ))
    } else {
        None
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
