//! Top-level CircleCI options read from the raw config: setup job, checkout and services.
use anyhow::{Result, bail};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub(crate) struct ServiceDefinition {
    pub(crate) image: String,
    pub(crate) environment: Option<Mapping>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SetupOptions {
    pub(crate) image: Option<String>,
    pub(crate) resource_class: Option<String>,
    pub(crate) compile_cigen: bool,
    pub(crate) compile_repository: Option<String>,
    pub(crate) compile_ref: Option<String>,
    pub(crate) compile_path: Option<String>,
    pub(crate) self_check: Option<SelfCheckOptions>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SelfCheckOptions {
    pub(crate) enabled: bool,
    pub(crate) commit_on_diff: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CheckoutConfig {
    pub(crate) shallow: bool,
    pub(crate) fetch_options: Option<String>,
    pub(crate) tag_fetch_options: Option<String>,
    pub(crate) clone_options: Option<String>,
    pub(crate) keyscan_github: bool,
    pub(crate) keyscan_gitlab: bool,
    pub(crate) keyscan_bitbucket: bool,
}

pub(crate) fn extract_services(raw_config: &Value) -> BTreeMap<String, ServiceDefinition> {
    let mut services = BTreeMap::new();

    let Value::Mapping(root) = raw_config else {
        return services;
    };

    let Some(Value::Mapping(service_map)) = root.get(&Value::String("services".into())) else {
        return services;
    };

    for (key, value) in service_map {
        let Some(name) = key.as_str() else { continue };
        let Value::Mapping(definition) = value else {
            continue;
        };

        let Some(image_value) = definition.get(&Value::String("image".into())) else {
            continue;
        };

        let Some(image) = image_value.as_str() else {
            continue;
        };

        let environment = definition
            .get(&Value::String("environment".into()))
            .and_then(Value::as_mapping)
            .cloned();

        services.insert(
            name.to_string(),
            ServiceDefinition {
                image: image.to_string(),
                environment,
            },
        );
    }

    services
}

pub(crate) fn extract_setup_options(raw_config: &Value) -> Result<SetupOptions> {
    let mut options = SetupOptions::default();

    let Some(value) = raw_config
        .as_mapping()
        .and_then(|map| map.get(&Value::String("setup_options".into())))
    else {
        return Ok(options);
    };

    let Value::Mapping(map) = value else {
        bail!("setup_options must be a mapping")
    };

    if let Some(image) = map
        .get(&Value::String("image".into()))
        .and_then(Value::as_str)
    {
        options.image = Some(image.to_string());
    }

    if let Some(resource_class) = map
        .get(&Value::String("resource_class".into()))
        .and_then(Value::as_str)
    {
        options.resource_class = Some(resource_class.to_string());
    }

    if let Some(compile) = map
        .get(&Value::String("compile_cigen".into()))
        .and_then(Value::as_bool)
    {
        options.compile_cigen = compile;
    }

    if let Some(repo) = map
        .get(&Value::String("compile_repository".into()))
        .and_then(Value::as_str)
    {
        options.compile_repository = Some(repo.to_string());
    }

    if let Some(rev) = map
        .get(&Value::String("compile_ref".into()))
        .and_then(Value::as_str)
    {
        options.compile_ref = Some(rev.to_string());
    }

    if let Some(path) = map
        .get(&Value::String("compile_path".into()))
        .and_then(Value::as_str)
    {
        options.compile_path = Some(path.to_string());
    }

    if let Some(Value::Mapping(self_map)) = map.get(&Value::String("self_check".into())) {
        let enabled = self_map
            .get(&Value::String("enabled".into()))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let commit_on_diff = self_map
            .get(&Value::String("commit_on_diff".into()))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        options.self_check = Some(SelfCheckOptions {
            enabled,
            commit_on_diff,
        });
    }

    if options.compile_cigen
        && options.compile_repository.is_none()
        && options.compile_path.is_none()
        && options.compile_ref.is_none()
    {
        // Compiling from the current repository is acceptable, so no explicit repository is required.
    }

    Ok(options)
}

pub(crate) fn extract_checkout_config(raw_config: &Value) -> CheckoutConfig {
    let mut config = CheckoutConfig::default();

    let Some(value) = raw_config
        .as_mapping()
        .and_then(|map| map.get(&Value::String("checkout".into())))
    else {
        return config;
    };

    match value {
        Value::Bool(false) => {
            config.shallow = true;
        }
        Value::Mapping(map) => {
            if let Some(shallow) = map
                .get(&Value::String("shallow".into()))
                .and_then(Value::as_bool)
            {
                config.shallow = shallow;
            }

            if let Some(fetch_options) = map
                .get(&Value::String("fetch_options".into()))
                .and_then(Value::as_str)
            {
                config.fetch_options = Some(fetch_options.to_string());
            }

            if let Some(tag_fetch_options) = map
                .get(&Value::String("tag_fetch_options".into()))
                .and_then(Value::as_str)
            {
                config.tag_fetch_options = Some(tag_fetch_options.to_string());
            }

            if let Some(clone_options) = map
                .get(&Value::String("clone_options".into()))
                .and_then(Value::as_str)
            {
                config.clone_options = Some(clone_options.to_string());
            }

            if let Some(keyscan) = map.get(&Value::String("keyscan".into()))
                && let Value::Mapping(keyscan_map) = keyscan
            {
                if let Some(val) = keyscan_map
                    .get(&Value::String("github".into()))
                    .and_then(Value::as_bool)
                {
                    config.keyscan_github = val;
                }
                if let Some(val) = keyscan_map
                    .get(&Value::String("gitlab".into()))
                    .and_then(Value::as_bool)
                {
                    config.keyscan_gitlab = val;
                }
                if let Some(val) = keyscan_map
                    .get(&Value::String("bitbucket".into()))
                    .and_then(Value::as_bool)
                {
                    config.keyscan_bitbucket = val;
                }
            }
        }
        _ => {}
    }

    config
}
