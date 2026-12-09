//! A job's service containers. mockci starts none, but it gives steps the `job` context GitHub
//! would, so a step that looks a service up (`job.services.db.ports['5432']`) sees what it
//! would on a runner.

use crate::expr::Value;
use crate::yaml::{check_keys, optional_scalar, scalar};
use anyhow::{Context, Result, bail};
use serde_yaml::{Mapping, Value as Yaml};
use std::collections::BTreeMap;

const SERVICE_KEYS: &[&str] = &[
    "image",
    "env",
    "ports",
    "volumes",
    "options",
    "credentials",
    "command",
    "entrypoint",
];

/// Where Docker starts handing out free host ports.
const FIRST_FREE_PORT: u32 = 32768;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Service {
    /// Each published container port, as GitHub names it (`5432`), to its host port.
    pub ports: BTreeMap<String, String>,
}

/// Parses a job's `services:`. A port with no host port gets the next free one, counting up
/// from Docker's first, across the job's services in order.
pub fn parse(job: &Mapping) -> Result<BTreeMap<String, Service>> {
    let Some(services) = job.get("services") else {
        return Ok(BTreeMap::new());
    };
    let Yaml::Mapping(services) = services else {
        bail!("`services` must be a mapping of service ids to services");
    };
    let mut next_free = FIRST_FREE_PORT;
    let mut parsed = BTreeMap::new();
    for (id, service) in services {
        let id = scalar(id)?;
        let Yaml::Mapping(service) = service else {
            bail!("service `{id}` must be a mapping");
        };
        check_keys(service, SERVICE_KEYS, "service").with_context(|| format!("service `{id}`"))?;
        if optional_scalar(service, "image")?.is_none() {
            bail!("service `{id}` needs an `image`");
        }
        // GitHub takes each as one string, which the runner splits at spaces.
        for key in ["command", "entrypoint"] {
            if service.get(key).is_some_and(|value| !value.is_string()) {
                bail!("service `{id}`: `{key}` must be one string, such as `{key}: --flag value`");
            }
        }
        let mut ports = BTreeMap::new();
        for port in service
            .get("ports")
            .and_then(Yaml::as_sequence)
            .into_iter()
            .flatten()
        {
            let port = scalar(port)?;
            let (host, container) = match port.split_once(':') {
                Some((host, container)) => (Some(host.to_string()), container),
                None => (None, port.as_str()),
            };
            let container = container.strip_suffix("/tcp").unwrap_or(container);
            if container.parse::<u16>().is_err() {
                bail!("service `{id}`: `{port}` isn't a port; write `5432` or `5432:5432`");
            }
            let host = host.unwrap_or_else(|| {
                next_free += 1;
                (next_free - 1).to_string()
            });
            ports.insert(container.to_string(), host);
        }
        parsed.insert(id, Service { ports });
    }
    Ok(parsed)
}

/// The `job` context: its status, and `container` and `services` when the job has them.
pub fn job_context(
    status: &str,
    container: Option<&str>,
    services: &BTreeMap<String, Service>,
) -> Value {
    let mut job = vec![("status".to_string(), Value::string(status))];
    if container.is_some() {
        job.push((
            "container".into(),
            Value::object([
                ("id", Value::string("mockci-container")),
                ("network", Value::string("mockci-network")),
            ]),
        ));
    }
    if !services.is_empty() {
        let services = services.iter().map(|(id, service)| {
            let ports = service
                .ports
                .iter()
                .map(|(container, host)| (container.clone(), Value::string(host.clone())));
            let service = Value::object([
                ("id", Value::string(format!("mockci-service-{id}"))),
                ("network", Value::string("mockci-network")),
                ("ports", Value::object(ports)),
            ]);
            (id.clone(), service)
        });
        job.push(("services".into(), Value::object(services)));
    }
    Value::object(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(service: &str) -> Mapping {
        serde_yaml::from_str(&format!("services:\n  db:\n{service}")).unwrap()
    }

    /// A service's `command` and `entrypoint` are strings, as GitHub takes them (#541).
    #[test]
    fn a_command_and_an_entrypoint_are_strings() {
        let parsed = parse(&job(
            "    image: redis:7.4\n    entrypoint: docker-entrypoint.sh\n    command: redis-server --save \"\" --appendonly no\n",
        ));
        assert!(parsed.is_ok(), "{parsed:?}");
        for key in ["command", "entrypoint"] {
            let error =
                parse(&job(&format!("    image: redis:7.4\n    {key}: [a, b]\n"))).unwrap_err();
            assert!(
                format!("{error:#}").contains("must be one string"),
                "{error:#}"
            );
        }
    }
}
