//! Top-level services, as the jobs that name them render them.
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub(crate) struct ServiceDefinition {
    pub(crate) image: String,
    pub(crate) environment: Option<Mapping>,
    /// The registry login (`credentials: { username, password }`), rendered as the image's
    /// `auth`.
    pub(crate) credentials: Option<Mapping>,
    /// The image's `entrypoint` and `command`, as written (a list, or a string).
    pub(crate) entrypoint: Option<Value>,
    pub(crate) command: Option<Value>,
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
        let credentials = definition
            .get(&Value::String("credentials".into()))
            .and_then(Value::as_mapping)
            .cloned();

        services.insert(
            name.to_string(),
            ServiceDefinition {
                image: image.to_string(),
                environment,
                credentials,
                entrypoint: definition.get(&Value::String("entrypoint".into())).cloned(),
                command: definition.get(&Value::String("command".into())).cloned(),
            },
        );
    }

    services
}
