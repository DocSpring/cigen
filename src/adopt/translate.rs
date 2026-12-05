//! A GitHub Actions workflow as a cigen workflow: its keys in the workflow's `github:` block, and
//! each job as a cigen job, with whatever cigen doesn't model kept in the job's `github:` block.

use super::checkout::{Checkout, leading_checkout};
use super::report::{Code, Report};
use crate::schema::is_container_image;
use serde_yaml::{Mapping, Value};

/// A workflow as cigen config.
#[derive(Debug, Clone, PartialEq)]
pub struct Workflow {
    /// The workflow's settings: `{github: {on, permissions, ...}}`
    pub settings: Mapping,
    /// Each job's id and config, in the original order
    pub jobs: Vec<(String, Mapping)>,
    /// The jobs whose leading checkout step moved to `checkout:`
    pub moved_checkouts: Vec<String>,
}

/// Translates the workflow `name` (its file name without the extension), or says why it can't.
pub fn workflow(name: &str, original: &Value, report: &mut Report) -> Result<Workflow, String> {
    let Some(root) = original.as_mapping() else {
        return Err("the file isn't a mapping".into());
    };
    let Some(jobs) = root.get("jobs").and_then(Value::as_mapping) else {
        return Err("it has no `jobs` mapping".into());
    };
    let mut github = Mapping::new();
    for (key, value) in root {
        if key.as_str() != Some("jobs") {
            github.insert(key.clone(), value.clone());
        }
    }
    let mut settings = Mapping::new();
    if !github.is_empty() {
        settings.insert("github".into(), Value::Mapping(github));
    }
    let mut translated = Workflow {
        settings,
        jobs: Vec::new(),
        moved_checkouts: Vec::new(),
    };
    for (id, definition) in jobs {
        let Some(id) = id.as_str() else {
            return Err("a job id isn't a string".into());
        };
        if id.starts_with("cigen_") {
            return Err(format!(
                "job `{id}` starts with `cigen_`, which cigen keeps for its own jobs"
            ));
        }
        let Some(definition) = definition.as_mapping() else {
            return Err(format!("job `{id}` isn't a mapping"));
        };
        let (job, moved) = self::job(name, id, definition, report)?;
        if moved {
            translated.moved_checkouts.push(id.to_string());
        }
        translated.jobs.push((id.to_string(), job));
    }
    Ok(translated)
}

/// Translates one job. Returns it and whether its leading checkout moved to `checkout:`.
fn job(
    workflow: &str,
    id: &str,
    original: &Mapping,
    report: &mut Report,
) -> Result<(Mapping, bool), String> {
    if original.contains_key("uses") {
        return Err(format!(
            "job `{id}` calls a reusable workflow (`uses:`), which cigen can't express yet"
        ));
    }
    let Some(steps) = original.get("steps").and_then(Value::as_sequence) else {
        return Err(format!("job `{id}` has no `steps` list"));
    };
    let mut job = Mapping::new();
    let mut github = Mapping::new();
    let mut handled = vec!["steps", "needs"];

    let runs_on = original.get("runs-on");
    let label = runs_on
        .and_then(Value::as_str)
        .filter(|label| !is_container_image(label));
    match (original.get("container"), label) {
        // A container image on GitHub's default runner is a cigen `image`.
        (Some(Value::String(image)), Some("ubuntu-latest")) => {
            job.insert("image".into(), image.as_str().into());
            handled.extend(["container", "runs-on"]);
        }
        (None, Some(label)) => {
            job.insert("image".into(), label.into());
            handled.push("runs-on");
        }
        _ => {}
    }

    match original.get("needs") {
        Some(Value::String(need)) => {
            job.insert("needs".into(), vec![Value::from(need.as_str())].into());
        }
        Some(needs) => {
            job.insert("needs".into(), needs.clone());
        }
        None => {}
    }

    if let Some(Value::Mapping(env)) = original.get("env")
        && env.values().all(is_env_text)
    {
        job.insert("env".into(), Value::Mapping(env.clone()));
        handled.push("env");
    }

    let mut steps = steps.clone();
    let moved = match leading_checkout(&steps) {
        Checkout::Movable(with) => {
            steps.remove(0);
            if !with.is_empty() {
                job.insert("checkout".into(), Value::Mapping(with));
            }
            report.add(
                Code::CheckoutMoved,
                workflow,
                Some(id),
                Some(0),
                "the leading `actions/checkout@v4` step is cigen's own checkout now",
            );
            true
        }
        Checkout::Kept { index, why } => {
            report.add(Code::CheckoutKept, workflow, Some(id), Some(index), why);
            false
        }
        Checkout::None => false,
    };
    job.insert("steps".into(), Value::Sequence(steps));

    let mut passed = Vec::new();
    for (key, value) in original {
        let name = key.as_str().unwrap_or_default();
        if !handled.contains(&name) {
            github.insert(key.clone(), value.clone());
            passed.push(format!("`{name}`"));
        }
    }
    if !github.is_empty() {
        report.add(
            Code::PassedThrough,
            workflow,
            Some(id),
            None,
            format!("kept in the job's `github:` block: {}", passed.join(", ")),
        );
        job.insert("github".into(), Value::Mapping(github));
    }
    Ok((job, moved))
}

/// A value cigen's `env` takes and renders as the same text: a string, number or boolean.
fn is_env_text(value: &Value) -> bool {
    matches!(value, Value::String(_) | Value::Number(_) | Value::Bool(_))
}
