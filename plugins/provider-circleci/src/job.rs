//! One job in the main config, and the checkout step every job starts with.
use crate::context::{CircleciContext, JobVariant};
use crate::job_status::{
    build_job_completion_marker_step, build_job_runtime_hash_step, build_job_status_save_step,
};
use crate::options::CheckoutConfig;
use crate::steps::convert_steps_list;
use crate::yaml::parse_yaml_value;
use anyhow::{Result, bail};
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

    let mut map = Mapping::new();

    let mut docker_entries = Vec::new();
    if !job.image.is_empty() {
        let mut image_map = Mapping::new();
        image_map.insert(
            Value::String("image".into()),
            Value::String(job.image.clone()),
        );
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
                if let Some(env) = &definition.environment {
                    service_map.insert(
                        Value::String("environment".into()),
                        Value::Mapping(env.clone()),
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

    if let Some(parallelism_value) = job.extra.get("parallelism") {
        map.insert(
            Value::String("parallelism".into()),
            parse_yaml_value(parallelism_value)?,
        );
    }

    let mut steps = vec![build_checkout_invocation(&context.checkout)];
    if !job.source_files.is_empty() {
        steps.push(build_job_runtime_hash_step(job, &context.config_flag));
    }
    steps.extend(convert_steps_list(&job.steps)?);
    if !job.source_files.is_empty() {
        steps.push(build_job_completion_marker_step(job, &context.config_flag));
        steps.push(build_job_status_save_step(job));
    }
    map.insert(Value::String("steps".into()), Value::Sequence(steps));

    Ok(Some(Value::Mapping(map)))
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
