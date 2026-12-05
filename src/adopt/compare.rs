//! The round trip: each original workflow against the one cigen generates from the adopted
//! config, compared as data. What cigen adds that changes nothing (its checkout step where the
//! original had the same one, the step that prepares Node only under `act`, step names it gives
//! its own steps) is left out; every other difference is reported.

use super::checkout::CIGEN_CHECKOUT;
use super::report::{Code, Report};
use serde_yaml::{Mapping, Value};

/// Compares the workflow `name`'s original with what cigen generated. `moved` lists the jobs whose
/// leading checkout step moved to `checkout:`.
pub fn compare(
    name: &str,
    original: &Value,
    generated: &Value,
    moved: &[String],
    report: &mut Report,
) {
    let empty = Mapping::new();
    let original = original.as_mapping().unwrap_or(&empty);
    let generated = generated.as_mapping().unwrap_or(&empty);
    let mut differ = |job: Option<&str>, step: Option<usize>, message: String| {
        report.add(Code::RoundTripDifference, name, job, step, message);
    };
    for key in keys(original, generated) {
        if key == "jobs" {
            continue;
        }
        let (was, now) = (original.get(&key), generated.get(&key));
        if normal(was) != normal(now) {
            differ(None, None, changed(&format!("`{key}`"), was, now));
        }
    }
    let jobs = |root: &Mapping| root.get("jobs").and_then(Value::as_mapping).cloned();
    let (original_jobs, generated_jobs) = (
        jobs(original).unwrap_or_default(),
        jobs(generated).unwrap_or_default(),
    );
    for id in keys(&original_jobs, &generated_jobs) {
        let (Some(was), Some(now)) = (
            original_jobs.get(&id).and_then(Value::as_mapping),
            generated_jobs.get(&id).and_then(Value::as_mapping),
        ) else {
            let message = if original_jobs.contains_key(&id) {
                "the generated workflow has no such job"
            } else {
                "the generated workflow adds this job"
            };
            differ(Some(&id), None, message.to_string());
            continue;
        };
        let checkout_moved = moved.contains(&id);
        compare_job(was, now, checkout_moved, &mut |step, message| {
            differ(Some(&id), step, message)
        });
    }
}

fn compare_job(
    original: &Mapping,
    generated: &Mapping,
    checkout_moved: bool,
    differ: &mut dyn FnMut(Option<usize>, String),
) {
    let steps = |job: &Mapping| {
        job.get("steps")
            .and_then(Value::as_sequence)
            .cloned()
            .unwrap_or_default()
    };
    let mut was = steps(original);
    let mut now: Vec<Value> = steps(generated)
        .into_iter()
        .filter(|step| !is_act_only(step))
        .collect();
    if now.first().is_some_and(is_cigen_checkout) {
        let cigen = now.remove(0);
        if checkout_moved {
            let original = was.remove(0);
            if normal(original.get("with")) != normal(cigen.get("with")) {
                differ(
                    Some(0),
                    changed("the checkout's `with:`", original.get("with"), cigen.get("with")),
                );
            }
        } else {
            differ(
                None,
                format!("cigen adds an `{CIGEN_CHECKOUT}` step before the job's own steps"),
            );
        }
    }
    let offset = usize::from(checkout_moved);
    if was.len() != now.len() {
        differ(
            None,
            format!(
                "the original has {} step(s) and the generated job {}",
                was.len() + offset,
                now.len() + offset
            ),
        );
    }
    for (index, (was, now)) in was.iter().zip(&now).enumerate() {
        if normal(Some(was)) != normal(Some(now)) {
            differ(
                Some(index + offset),
                changed("the step", Some(was), Some(now)),
            );
        }
    }
    for key in keys(original, generated) {
        if key == "steps" {
            continue;
        }
        let (was, now) = (original.get(&key), generated.get(&key));
        let (was, now) = match key.as_str() {
            "container" => (was.map(container), now.map(container)),
            "needs" => (was.map(list), now.map(list)),
            _ => (was.cloned(), now.cloned()),
        };
        if normal(was.as_ref()) != normal(now.as_ref()) {
            differ(None, changed(&format!("`{key}`"), was.as_ref(), now.as_ref()));
        }
    }
}

/// Every key of either mapping, as text, the original's first.
fn keys(a: &Mapping, b: &Mapping) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for key in a.keys().chain(b.keys()).filter_map(Value::as_str) {
        if !keys.iter().any(|seen| seen == key) {
            keys.push(key.to_string());
        }
    }
    keys
}

/// `container: image` is `container: {image: image}`.
fn container(value: &Value) -> Value {
    match value {
        Value::String(image) => {
            let mut mapping = Mapping::new();
            mapping.insert("image".into(), image.as_str().into());
            Value::Mapping(mapping)
        }
        other => other.clone(),
    }
}

/// `needs: build` is `needs: [build]`.
fn list(value: &Value) -> Value {
    match value {
        Value::String(_) => Value::Sequence(vec![value.clone()]),
        other => other.clone(),
    }
}

/// A value as GitHub reads it: nulls and an empty `with:` left out, and an `env` value as text.
fn normal(value: Option<&Value>) -> Option<Value> {
    fn walk(value: &Value, in_env: bool) -> Option<Value> {
        match value {
            Value::Null => None,
            Value::Mapping(mapping) => {
                let mut out = Mapping::new();
                for (key, value) in mapping {
                    let name = key.as_str().unwrap_or_default();
                    let Some(value) = walk(value, name == "env") else {
                        continue;
                    };
                    if name == "with" && value.as_mapping().is_some_and(Mapping::is_empty) {
                        continue;
                    }
                    let value = if in_env { as_text(value) } else { value };
                    out.insert(key.clone(), value);
                }
                Some(Value::Mapping(out))
            }
            Value::Sequence(items) => Some(Value::Sequence(
                items.iter().filter_map(|item| walk(item, false)).collect(),
            )),
            Value::Tagged(tagged) => walk(&tagged.value, in_env),
            other => Some(other.clone()),
        }
    }
    value.and_then(|value| walk(value, false))
}

fn as_text(value: Value) -> Value {
    match value {
        Value::Bool(flag) => Value::String(flag.to_string()),
        Value::Number(number) => Value::String(number.to_string()),
        other => other,
    }
}

fn is_cigen_checkout(step: &Value) -> bool {
    step.get("uses").and_then(Value::as_str) == Some(CIGEN_CHECKOUT)
        && step.get("name").and_then(Value::as_str) == Some("Checkout repository")
}

/// The step cigen adds that only runs under `act`, to give actions a Node runtime.
fn is_act_only(step: &Value) -> bool {
    step.get("name").and_then(Value::as_str) == Some("Prepare Node runtime for actions")
        && step.get("if").and_then(Value::as_str) == Some("${{ env.ACT == 'true' }}")
}

/// "`key`: the original has X; the generated workflow has Y", values inline and shortened.
fn changed(what: &str, was: Option<&Value>, now: Option<&Value>) -> String {
    let show = |value: Option<&Value>| match value {
        None => "nothing".to_string(),
        Some(value) => {
            let text = serde_json::to_string(value).unwrap_or_else(|_| format!("{value:?}"));
            if text.chars().count() > 160 {
                format!("{}…", text.chars().take(160).collect::<String>())
            } else {
                text
            }
        }
    };
    format!(
        "{what}: the original has {}; the generated workflow has {}",
        show(was),
        show(now)
    )
}
