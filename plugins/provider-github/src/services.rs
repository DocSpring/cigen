//! Renders the services a job names (`services: [postgres]`) from the top-level `services`
//! definitions as GitHub service containers.
use crate::context::Context;
use anyhow::{Result, bail};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// Keys a GitHub service container can have, besides `image` and cigen's `environment`.
const SERVICE_KEYS: &[&str] = &[
    "command",
    "credentials",
    "entrypoint",
    "env",
    "options",
    "ports",
    "volumes",
];

/// Adds the job's services to `job_map`, beside any its `github:` block already defines.
pub(crate) fn add_services(
    job: &JobDefinition,
    context: &Context,
    job_map: &mut Mapping,
) -> Result<()> {
    if job.services.is_empty() {
        return Ok(());
    }
    let mut services = match job_map.remove("services") {
        Some(Value::Mapping(existing)) => existing,
        None => Mapping::new(),
        Some(_) => bail!("job '{}': `github.services` must be a mapping", job.id),
    };
    for name in &job.services {
        let Some(definition) = context.services.get(name.as_str()) else {
            bail!(
                "job '{}' names service '{name}', which isn't defined under the top-level `services`",
                job.id
            );
        };
        // A module's service that another job defines differently has a key of its own
        // (`postgres@<job>`, `cigen::modules::service_id`): the job runs it under the id before
        // the `@`, which no name in the config's own `services` may hold.
        let id = name.split('@').next().unwrap_or(name);
        if services.contains_key(id) {
            bail!(
                "job '{}' defines service '{id}' twice: in `services` and in its `github:` block",
                job.id
            );
        }
        let rendered = render_service(definition)
            .map_err(|error| anyhow::anyhow!("job '{}', service '{id}': {error}", job.id))?;
        services.insert(Value::String(id.to_string()), Value::Mapping(rendered));
    }
    job_map.insert(Value::String("services".into()), Value::Mapping(services));
    Ok(())
}

fn render_service(definition: &Value) -> Result<Mapping> {
    let Value::Mapping(definition) = definition else {
        bail!("a service must be a mapping with an `image`");
    };
    let mut rendered = Mapping::new();
    match definition.get("image") {
        Some(Value::String(image)) => {
            rendered.insert(Value::String("image".into()), Value::String(image.clone()));
        }
        _ => bail!("a service needs an `image`"),
    }
    if definition.contains_key("environment") && definition.contains_key("env") {
        bail!("set `environment` or `env`, not both");
    }
    for (key, value) in definition {
        let key = key.as_str().unwrap_or_default();
        match key {
            "image" => {}
            "environment" => {
                rendered.insert(Value::String("env".into()), value.clone());
            }
            // GitHub takes each as one string (CircleCI also takes a list).
            "command" | "entrypoint" if !value.is_string() => bail!(
                "a GitHub service's `{key}` is a string, such as `{key}: server /data`, not a list"
            ),
            _ if SERVICE_KEYS.contains(&key) => {
                rendered.insert(Value::String(key.into()), value.clone());
            }
            _ => bail!(
                "`{key}` is not a key of a GitHub service container. It can have: image, environment, {}.",
                SERVICE_KEYS.join(", ")
            ),
        }
    }
    Ok(rendered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn context<'a>(
        services: &str,
        commands: &'a BTreeMap<String, cigen::plugin::protocol::CommandDefinition>,
    ) -> Context<'a> {
        Context {
            default_branch: "main".to_string(),
            commands,
            services: serde_yaml::from_str(services).unwrap(),
            workflow_defaults: Mapping::new(),
            config_flag: String::new(),
            install: crate::context::Install::Job("build_cigen".into()),
            workflow_working_directory: false,
            merge_queue: false,
            workflow_permissions: None,
            workflow_env_text: String::new(),
            pass_store: None,
            act_node: false,
            planner_sparse: Default::default(),
            gate_names: Default::default(),
            planner_runners: Default::default(),
        }
    }

    fn job(services: &[&str]) -> JobDefinition {
        JobDefinition {
            id: "test".into(),
            services: services.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn named_services_become_service_containers() {
        let commands = BTreeMap::new();
        let ctx = context(
            "db:\n  image: postgres:16\n  environment:\n    POSTGRES_PASSWORD: secret\n  ports: ['5432:5432']\ncache:\n  image: redis:7\n",
            &commands,
        );
        let mut job_map = Mapping::new();
        add_services(&job(&["db"]), &ctx, &mut job_map).unwrap();
        assert_eq!(
            serde_yaml::to_string(&job_map).unwrap(),
            "services:\n  db:\n    image: postgres:16\n    env:\n      POSTGRES_PASSWORD: secret\n    ports:\n    - 5432:5432\n"
        );
    }

    #[test]
    fn unknown_services_and_keys_are_errors() {
        let commands = BTreeMap::new();
        let ctx = context(
            "db:\n  image: postgres:16\n  healthcheck: pg_isready\n",
            &commands,
        );
        let error = add_services(&job(&["cache"]), &ctx, &mut Mapping::new()).unwrap_err();
        assert!(
            error.to_string().contains("names service 'cache'"),
            "{error}"
        );

        let error = add_services(&job(&["db"]), &ctx, &mut Mapping::new()).unwrap_err();
        assert!(
            error.to_string().contains("`healthcheck` is not a key"),
            "{error}"
        );
    }

    /// `command` and `entrypoint` pass through as written: GitHub's service containers take
    /// both, as strings.
    #[test]
    fn a_services_command_and_entrypoint_pass_through() {
        let commands = BTreeMap::new();
        let ctx = context(
            "store:\n  image: minio/minio:latest\n  entrypoint: minio\n  command: server /data\n",
            &commands,
        );
        let mut job_map = Mapping::new();
        add_services(&job(&["store"]), &ctx, &mut job_map).unwrap();
        assert_eq!(
            serde_yaml::to_string(&job_map).unwrap(),
            "services:\n  store:\n    image: minio/minio:latest\n    entrypoint: minio\n    command: server /data\n"
        );
        let ctx = context(
            "store:\n  image: minio/minio:latest\n  command: [server, /data]\n",
            &commands,
        );
        let error = add_services(&job(&["store"]), &ctx, &mut Mapping::new()).unwrap_err();
        assert!(
            error.to_string().contains("`command` is a string"),
            "{error}"
        );
    }
}
