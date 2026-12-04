//! A job's `circleci:` block, as it reaches the generated config. Most keys are CircleCI job
//! keys (`working_directory`, `shell`, `machine`, ...) and go into the job unchanged.
//! `environment` merges with the job's `env:`. The keys CircleCI reads on a workflow's job entry
//! (`context`, `serial-group`) go on that entry. A key that would clash with what cigen writes is
//! an error that says what to write instead.
use crate::yaml::parse_yaml_value;
use anyhow::{Result, bail};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// Keys cigen reads itself rather than passing through: `type` (only `approval`), and the two
/// `job_settings` writes in their usual place.
const READ_BY_CIGEN: &[&str] = &["type", "resource_class", "parallelism"];

/// Keys of a workflow's job entry that go there unchanged.
const WORKFLOW_ENTRY_KEYS: &[&str] = &["context", "serial-group"];

/// Keys that would replace or fight what cigen generates, and what to write instead.
fn refused(key: &str) -> Option<&'static str> {
    Some(match key {
        "steps" => "write the job's steps in its own `steps:`, so cigen hashes and renders them",
        "requires" => "use the job's `needs`, which cigen turns into `requires`",
        "name" => "the job's id is its name in the workflow",
        "matrix" => "use the job's `matrix:`",
        "filters" => {
            "a job that a filter leaves out never reports to `cigen_gate`, which then fails; run the workflow conditionally with `run_when` instead"
        }
        "pre-steps" | "post-steps" => "put those steps in the job's own `steps:`",
        "override-with" => "cigen doesn't support orb job overrides",
        _ => return None,
    })
}

/// The executor keys CircleCI allows one of. cigen writes `docker` from `image` and `services`.
const EXECUTOR_KEYS: &[&str] = &["docker", "machine", "macos", "executor"];

/// The `image` a job gets when it sets none: a GitHub runner label, not a Docker image.
const DEFAULT_IMAGE: &str = "ubuntu-latest";

/// The Docker image cigen writes from the job's `image`. A job that left `image` unset runs on
/// the setup job's pinned `cimg/base`, or on no image at all when it sets its own executor in its
/// `circleci:` block.
pub(crate) fn docker_image(job: &JobDefinition) -> Option<&str> {
    match job.image.as_str() {
        "" => None,
        DEFAULT_IMAGE if EXECUTOR_KEYS.iter().any(|key| job.extra.contains_key(*key)) => None,
        DEFAULT_IMAGE => Some(crate::setup_job::SETUP_IMAGE),
        image => Some(image),
    }
}

/// Adds the block's job keys to `map`, the job's definition as cigen wrote it so far (`docker`
/// from `image` and `services`, `environment` from `env`).
pub(crate) fn add_job_keys(job: &JobDefinition, map: &mut Mapping) -> Result<()> {
    if let Some(raw) = job.extra.get("type")
        && parse_yaml_value(raw)?.as_str() != Some("approval")
    {
        bail!(
            "job `{}` sets `type: {}` in its `circleci:` block; cigen supports only `type: approval`",
            job.id,
            raw.trim()
        );
    }
    for (key, raw) in &job.extra {
        if READ_BY_CIGEN.contains(&key.as_str()) || WORKFLOW_ENTRY_KEYS.contains(&key.as_str()) {
            continue;
        }
        if let Some(instead) = refused(key) {
            bail!(
                "job `{}` sets `{key}` in its `circleci:` block, which cigen doesn't pass through: {instead}",
                job.id
            );
        }
        let value = parse_yaml_value(raw)?;
        if key == "environment" {
            merge_environment(job, map, value)?;
            continue;
        }
        if EXECUTOR_KEYS.contains(&key.as_str()) && map.contains_key("docker") {
            bail!(
                "job `{}` sets `{key}` in its `circleci:` block and an `image` or `services`, from which cigen writes `docker`. CircleCI runs a job on one executor: remove `image` and `services` to set `{key}` yourself, or remove `{key}`",
                job.id
            );
        }
        map.insert(Value::String(key.clone()), value);
    }
    Ok(())
}

fn merge_environment(job: &JobDefinition, map: &mut Mapping, value: Value) -> Result<()> {
    let Value::Mapping(block) = value else {
        bail!(
            "job `{}` has a `circleci: {{ environment }}` that isn't a mapping of names to values",
            job.id
        );
    };
    let environment = map
        .entry(Value::String("environment".into()))
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    let Value::Mapping(environment) = environment else {
        unreachable!("cigen writes `environment` as a mapping");
    };
    for (name, value) in block {
        if environment.contains_key(&name) {
            bail!(
                "job `{}`: `{}` is set in both its `env:` and its `circleci: {{ environment }}`. Set it in one",
                job.id,
                name.as_str().unwrap_or("?")
            );
        }
        environment.insert(name, value);
    }
    Ok(())
}

/// The block's keys for the job's workflow entry (`context`, `serial-group`).
pub(crate) fn workflow_entry_keys(job: &JobDefinition) -> Result<Mapping> {
    let mut entry = Mapping::new();
    for key in WORKFLOW_ENTRY_KEYS {
        if let Some(raw) = job.extra.get(*key) {
            entry.insert(Value::String((*key).into()), parse_yaml_value(raw)?);
        }
    }
    Ok(entry)
}
