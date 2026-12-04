//! Jobs that use pipeline values (`<< pipeline.parameters.suite >>`, `<< pipeline.git.branch >>`)
//! aren't planned. CircleCI fills those in when it compiles the config, so the same files can
//! run differently from one pipeline to the next, and a job's hash, which covers its files and
//! config, can't tell: a pass with one parameter value would skip a run with another.

use crate::commands::build_commands_map;
use crate::context::CircleciContext;
use crate::steps::convert_steps_list;
use anyhow::Result;
use serde_yaml::Value;
use std::collections::BTreeSet;

/// The ids of the jobs whose steps, environment or commands (and the commands those use) refer
/// to a pipeline value.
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
    let mut jobs = BTreeSet::new();
    for job in &context.schema.jobs {
        let steps = Value::Sequence(convert_steps_list(&job.steps)?);
        let uses = mentions(&steps)
            || invoked(&steps).iter().any(|c| using.contains(c))
            || job.env.values().any(|value| mentions_text(value));
        if uses {
            jobs.insert(job.id.clone());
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
