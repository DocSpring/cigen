//! A job's skip steps as they run, for tests that run them by hand: inline in the workflow, or
//! inside cigen's skip actions (`.github/cigen/skip-start`, #628) with the job's inputs.

use serde_yaml::{Mapping, Value};
use std::path::Path;

/// The job's step named `name`, if it has one.
fn own_step<'a>(workflow: &'a Value, job: &str, name: &str) -> Option<&'a Value> {
    workflow["jobs"][job]["steps"]
        .as_sequence()?
        .iter()
        .find(|step| step["name"].as_str() == Some(name))
}

/// The job's `skip-start` step's inputs and `env:` (the stated runners), and the action's own
/// step named `name`.
fn start_step(root: &Path, workflow: &Value, job: &str, name: &str) -> (Mapping, Value) {
    let (with, _, step) = start_step_env(root, workflow, job, name);
    (with, step)
}

fn start_step_env(
    root: &Path,
    workflow: &Value,
    job: &str,
    name: &str,
) -> (Mapping, Mapping, Value) {
    let start = workflow["jobs"][job]["steps"]
        .as_sequence()
        .expect("steps")
        .iter()
        .find(|step| step["uses"].as_str() == Some("./.github/cigen/skip-start"))
        .unwrap_or_else(|| panic!("job `{job}` has neither a step `{name}` nor skip-start"));
    let with = start["with"].as_mapping().cloned().unwrap_or_default();
    let env = start["env"].as_mapping().cloned().unwrap_or_default();
    let text = std::fs::read_to_string(root.join(".github/cigen/skip-start/action.yml")).unwrap();
    let action: Value = serde_yaml::from_str(&text).unwrap();
    let step = action["runs"]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|step| step["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("skip-start has no step `{name}`"))
        .clone();
    (with, env, step)
}

fn input(with: &Mapping, name: &str) -> String {
    with.get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// The job's hash step as a mapping with `run` and `env`, as it runs: the inline step, or
/// skip-start's with its inputs and the `skip-start` step's own `env:` in `env` (and
/// `GITHUB_WORKSPACE` as `.`, so run it from the project's root: a caller that drops the
/// runner's inherited `GITHUB_*` variables must leave this one). Its `env` holds `CIGEN_MATRIX` as the workflow writes it.
pub fn hash_step(root: &Path, workflow: &Value, job: &str) -> Value {
    if let Some(step) = own_step(workflow, job, "Compute source hash") {
        return step.clone();
    }
    let (with, mut env, step) = start_step_env(root, workflow, job, "Compute source hash");
    for (name, value) in [
        ("CIGEN_HASH_ARGS", input(&with, "hash-args")),
        ("CIGEN_DIGEST", input(&with, "digest")),
        ("GITHUB_WORKSPACE", ".".to_string()),
    ] {
        env.insert(name.into(), value.into());
    }
    if with.contains_key("matrix") {
        env.insert("CIGEN_MATRIX".into(), input(&with, "matrix").into());
    }
    let mut out = Mapping::new();
    out.insert("run".into(), step["run"].clone());
    out.insert("env".into(), Value::Mapping(env));
    Value::Mapping(out)
}

/// The key the job's pass is looked up under, with `${{ steps.compute_hash.outputs.job_hash }}`
/// where the hash goes.
pub fn skip_key(root: &Path, workflow: &Value, job: &str) -> String {
    if let Some(step) = own_step(workflow, job, "Restore skip cache") {
        return step["with"]["key"].as_str().unwrap().to_string();
    }
    let (with, step) = start_step(root, workflow, job, "Restore skip cache");
    step["with"]["key"]
        .as_str()
        .unwrap()
        .replace("${{ inputs.job }}", &input(&with, "job"))
}

/// The job's install step as a mapping with `run` and `env`: the inline `Install cigen <version>`
/// step, or skip-start's with the version in `CIGEN_VERSION`.
pub fn install_step(root: &Path, workflow: &Value, job: &str) -> Value {
    let inline = workflow["jobs"][job]["steps"]
        .as_sequence()
        .and_then(|steps| {
            steps.iter().find(|step| {
                step["name"]
                    .as_str()
                    .is_some_and(|name| name.starts_with("Install cigen"))
            })
        });
    if let Some(step) = inline {
        return step.clone();
    }
    let (with, step) = start_step(root, workflow, job, "Install cigen");
    let mut env = Mapping::new();
    env.insert("CIGEN_VERSION".into(), input(&with, "cigen-version").into());
    let mut out = Mapping::new();
    out.insert("run".into(), step["run"].clone());
    out.insert("env".into(), Value::Mapping(env));
    Value::Mapping(out)
}

/// A step's `env` (as `hash_step` and `install_step` give it) as pairs.
pub fn env_pairs(step: &Value) -> Vec<(String, String)> {
    step["env"]
        .as_mapping()
        .into_iter()
        .flatten()
        .map(|(name, value)| {
            (
                name.as_str().unwrap().to_string(),
                value.as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}
