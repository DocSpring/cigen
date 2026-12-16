//! One job in the main config, and the checkout step every job starts with.
use crate::context::{CircleciContext, JobVariant};
use crate::gate::marker_steps;
use crate::install::install_step;
use crate::options::CheckoutConfig;
use crate::passes::{ToolchainCheck, hash_step, record_steps, records_itself};
use crate::steps::convert_steps_list;
use crate::yaml::parse_yaml_value;
use anyhow::{Result, bail};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

pub(crate) fn convert_job(
    variant: &JobVariant,
    context: &CircleciContext,
) -> Result<Option<Value>> {
    let job = variant.job;

    // Skip approval jobs in definition list (they only appear in workflows)
    if let Some(extra_type) = job.extra.get("type")
        && let Ok(val) = parse_yaml_value(extra_type)
        && val.as_str() == Some("approval")
    {
        return Ok(None);
    }

    let mut map = job_settings(job, context)?;
    let checkout = job_checkout(job, &context.checkout)?;
    // The local clone's Prepare and Verify go around the checkout (`local_clone:`)
    let mut steps: Vec<Value> = crate::local_clone::prepare_step(job, &checkout)
        .into_iter()
        .collect();
    steps.push(build_checkout_invocation(&checkout));
    steps.extend(crate::local_clone::verify_step(job));
    steps.extend(crate::outputs::receive_steps(job, context)?);
    let planned = records_itself(job, context)?;
    let saves_outputs = crate::outputs::saves_outputs(job, context)?;
    if planned {
        steps.push(install_step(&context.version));
        steps.push(hash_step(job, context));
    }
    steps.extend(convert_steps_list(&job.steps)?);
    if saves_outputs {
        // Before the gate's marker: a job whose outputs fail their check never counts as passed.
        steps.extend(crate::outputs::pack_steps(job));
    }
    steps.extend(marker_steps(job));
    if planned {
        let check = if job.modules_digest.is_empty() {
            ToolchainCheck::None
        } else {
            ToolchainCheck::Own
        };
        let mut record = record_steps(
            job,
            check,
            context.store.as_ref(),
            crate::tag_pipelines::any(&context.triggers),
        );
        if saves_outputs {
            // After `Mark pass`, which halts a job that mustn't record, and before the marker.
            record.insert(1, crate::outputs::save_step(job));
        }
        steps.extend(record);
    } else if crate::recorder::has_recorder(job, context)? && !job.modules_digest.is_empty() {
        // Its recorder checks each container's toolchains.
        steps.extend(crate::toolchains::persist_steps(job));
    }
    map.insert(Value::String("steps".into()), Value::Sequence(steps));

    Ok(Some(Value::Mapping(map)))
}

/// Everything in the job's definition but its steps: its images and services, environment,
/// executor, resource class, parallelism and the rest of its `circleci:` block (`job_keys.rs`).
pub(crate) fn job_settings(job: &JobDefinition, context: &CircleciContext) -> Result<Mapping> {
    let mut map = Mapping::new();

    let mut docker_entries = Vec::new();
    if let Some(image) = crate::job_keys::docker_image(job) {
        let mut image_map = Mapping::new();
        image_map.insert(Value::String("image".into()), Value::String(image.into()));
        if let Some(credentials) = &job.image_credentials {
            image_map.insert(Value::String("auth".into()), login(credentials));
        }
        docker_entries.push(Value::Mapping(image_map));
    }

    if !job.services.is_empty() {
        for service in &job.services {
            if let Some(definition) = context.services.get(service) {
                let mut service_map = Mapping::new();
                service_map.insert(
                    Value::String("image".into()),
                    Value::String(definition.image.clone()),
                );
                for (key, value) in [
                    ("entrypoint", &definition.entrypoint),
                    ("command", &definition.command),
                ] {
                    if let Some(value) = value {
                        service_map.insert(Value::String(key.into()), value.clone());
                    }
                }
                if let Some(env) = &definition.environment {
                    service_map.insert(
                        Value::String("environment".into()),
                        Value::Mapping(env.clone()),
                    );
                }
                if let Some(credentials) = &definition.credentials {
                    service_map.insert(
                        Value::String("auth".into()),
                        Value::Mapping(credentials.clone()),
                    );
                }
                docker_entries.push(Value::Mapping(service_map));
            } else {
                bail!(
                    "Unknown CircleCI service '{service}' referenced by job '{}'",
                    job.id
                );
            }
        }
    }

    if !docker_entries.is_empty() {
        map.insert(
            Value::String("docker".into()),
            Value::Sequence(docker_entries),
        );
    }

    let mut env_map = Mapping::new();
    if !job.env.is_empty() {
        for (key, value) in &job.env {
            env_map.insert(Value::String(key.clone()), Value::String(value.clone()));
        }
    }

    if !env_map.is_empty() {
        map.insert(Value::String("environment".into()), Value::Mapping(env_map));
    }

    if !job.runner.is_empty() {
        map.insert(
            Value::String("executor".into()),
            Value::String(job.runner.clone()),
        );
    }

    if let Some(resource_class_value) = job.extra.get("resource_class") {
        let val = parse_yaml_value(resource_class_value)?;
        map.insert(Value::String("resource_class".into()), val);
    }

    if job.extra.contains_key("parallelism") {
        map.insert(
            Value::String("parallelism".into()),
            crate::passes::parallelism(job)?.into(),
        );
    }
    crate::job_keys::add_job_keys(job, &mut map)?;

    Ok(map)
}

/// The checkout a job runs: the project's, or the depth the job's own `checkout: { fetch-depth }`
/// asks for, as on GitHub (#790). `0` is CircleCI's full `checkout`, whatever the project's
/// checkout. A positive number is the shallow command with that depth for its clone and its
/// fetch. The setup job and the recorders, which only hash, check out the project's way.
pub(crate) fn job_checkout(
    job: &JobDefinition,
    project: &CheckoutConfig,
) -> Result<CheckoutConfig> {
    let Some(text) = job.checkout.get("fetch-depth") else {
        return Ok(project.clone());
    };
    match serde_yaml::from_str::<Value>(text)
        .ok()
        .as_ref()
        .and_then(Value::as_u64)
    {
        Some(0) => Ok(CheckoutConfig::default()),
        Some(depth) => Ok(CheckoutConfig {
            shallow: true,
            clone_options: Some(format!("--depth {depth}")),
            fetch_options: Some(format!("--depth {depth}")),
            ..project.clone()
        }),
        None => bail!(
            "job `{}`: `checkout: {{ fetch-depth: {} }}` must be a whole number on CircleCI: `0` for a full checkout, or the number of commits to fetch",
            job.id,
            text.trim()
        ),
    }
}

pub(crate) fn build_checkout_invocation(config: &CheckoutConfig) -> Value {
    if !config.shallow
        && config.fetch_options.is_none()
        && config.tag_fetch_options.is_none()
        && config.clone_options.is_none()
        && !config.keyscan_github
        && !config.keyscan_gitlab
        && !config.keyscan_bitbucket
    {
        return Value::String("checkout".into());
    }

    let mut params = Mapping::new();

    if let Some(clone) = &config.clone_options {
        params.insert(
            Value::String("clone_options".into()),
            Value::String(clone.clone()),
        );
    }

    if let Some(fetch) = &config.fetch_options {
        params.insert(
            Value::String("fetch_options".into()),
            Value::String(fetch.clone()),
        );
    }

    if let Some(tag_fetch) = &config.tag_fetch_options {
        params.insert(
            Value::String("tag_fetch_options".into()),
            Value::String(tag_fetch.clone()),
        );
    }

    if config.keyscan_github {
        params.insert(Value::String("keyscan_github".into()), Value::Bool(true));
    }
    if config.keyscan_gitlab {
        params.insert(Value::String("keyscan_gitlab".into()), Value::Bool(true));
    }
    if config.keyscan_bitbucket {
        params.insert(Value::String("keyscan_bitbucket".into()), Value::Bool(true));
    }

    let mut wrapper = Mapping::new();
    wrapper.insert(
        Value::String("cigen_shallow_checkout".into()),
        Value::Mapping(params),
    );
    Value::Mapping(wrapper)
}

/// A registry login as CircleCI's `auth` on a Docker image.
fn login(credentials: &cigen::plugin::protocol::ImageCredentials) -> Value {
    let mut auth = Mapping::new();
    auth.insert("username".into(), credentials.username.clone().into());
    auth.insert("password".into(), credentials.password.clone().into());
    Value::Mapping(auth)
}
