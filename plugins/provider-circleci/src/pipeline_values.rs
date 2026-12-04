//! Jobs that use pipeline values (`<< pipeline.parameters.suite >>`, `<< pipeline.git.branch >>`)
//! aren't planned. CircleCI fills those in when it compiles the config, so the same files can
//! run differently from one pipeline to the next, and a job's hash, which covers its files and
//! config, can't tell: a pass with one parameter value would skip a run with another. A job that
//! needs one isn't planned either, since it may use what that job made.

use crate::commands::build_commands_map;
use crate::context::CircleciContext;
use crate::job::{build_checkout_invocation, job_settings};
use crate::job_keys::workflow_entry_keys;
use crate::steps::convert_steps_list;
use anyhow::Result;
use serde_yaml::Value;
use std::collections::BTreeSet;

/// The ids of the jobs whose definition (images, services, environment, resource class), steps
/// or commands (and the commands those use) refer to a pipeline value, and of every job that
/// needs one of them, directly or through other jobs.
pub(crate) fn jobs_using_pipeline_values(context: &CircleciContext) -> Result<BTreeSet<String>> {
    let commands = build_commands_map(context)?;
    let mut using = BTreeSet::new();
    // A command uses pipeline values if its text does, or if a command it runs does.
    loop {
        let before = using.len();
        for (name, body) in &commands {
            if let Some(name) = name.as_str()
                && !using.contains(name)
                && (mentions(body) || invoked(body).iter().any(|c| using.contains(c)))
            {
                using.insert(name.to_string());
            }
        }
        if using.len() == before {
            break;
        }
    }
    let checkout = mentions(&build_checkout_invocation(&context.checkout));
    let mut jobs = BTreeSet::new();
    for job in &context.schema.jobs {
        let steps = Value::Sequence(convert_steps_list(&job.steps)?);
        let uses = checkout
            || mentions(&Value::Mapping(job_settings(job, context)?))
            || mentions(&Value::Mapping(workflow_entry_keys(job)?))
            || mentions(&steps)
            || invoked(&steps).iter().any(|c| using.contains(c));
        if uses {
            jobs.insert(job.id.clone());
        }
    }
    // A job that needs one of those may use what it made: a file in the workspace, an image.
    loop {
        let before = jobs.len();
        for job in &context.schema.jobs {
            if !jobs.contains(&job.id) && job.needs.iter().any(|need| jobs.contains(need)) {
                jobs.insert(job.id.clone());
            }
        }
        if jobs.len() == before {
            break;
        }
    }
    Ok(jobs)
}

fn mentions(value: &Value) -> bool {
    match value {
        Value::String(text) => mentions_text(text),
        Value::Sequence(items) => items.iter().any(mentions),
        Value::Mapping(map) => map.iter().any(|(k, v)| mentions(k) || mentions(v)),
        Value::Tagged(tagged) => mentions(&tagged.value),
        _ => false,
    }
}

/// Whether `text` has a `<< pipeline.… >>` tag (spaces after `<<` allowed).
fn mentions_text(text: &str) -> bool {
    text.match_indices("<<")
        .any(|(at, _)| text[at + 2..].trim_start().starts_with("pipeline."))
}

/// The names of the steps in `value` that could be commands: every step given by name.
fn invoked(value: &Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    collect(value, &mut names);
    names
}

fn collect(value: &Value, names: &mut BTreeSet<String>) {
    match value {
        Value::String(name) => {
            names.insert(name.clone());
        }
        Value::Mapping(map) => {
            for (key, inner) in map {
                if let Some(key) = key.as_str() {
                    names.insert(key.to_string());
                }
                collect(inner, names);
            }
        }
        Value::Sequence(items) => items.iter().for_each(|item| collect(item, names)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::mentions_text;

    #[test]
    fn finds_pipeline_tags() {
        assert!(mentions_text("sh run.sh << pipeline.parameters.suite >>"));
        assert!(mentions_text("echo <<pipeline.git.branch>>"));
        assert!(!mentions_text("echo << parameters.x >>"));
        assert!(!mentions_text("cat \\<<EOF"));
    }
}
