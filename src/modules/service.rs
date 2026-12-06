//! Service containers a module adds to a job. They're added to the config's `services` and
//! named in the job's `services:`, so each provider renders them as it renders services the
//! config defines itself.
use crate::schema::CigenConfig;
use anyhow::{Result, bail};
use serde::Serialize;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// A service container, in the top-level `services` format.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Service {
    pub image: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub environment: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<String>,
    /// The registry login that pulls the image, as references to secrets. Never serialized: a
    /// module's expansions go into the job's hash, and credentials don't change what runs.
    #[serde(skip)]
    pub credentials: Option<Credentials>,
}

/// A registry's `docker login` username and password, in the provider's syntax for a secret.
#[derive(Debug, Clone, PartialEq)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

impl Service {
    /// The definition as the config's `services` holds it.
    fn definition(&self) -> Value {
        let mut map = Mapping::new();
        map.insert("image".into(), self.image.clone().into());
        if !self.environment.is_empty() {
            let environment: Mapping = self
                .environment
                .iter()
                .map(|(key, value)| (key.clone().into(), value.clone().into()))
                .collect();
            map.insert("environment".into(), Value::Mapping(environment));
        }
        if !self.ports.is_empty() {
            let ports = self.ports.iter().cloned().map(Value::from).collect();
            map.insert("ports".into(), Value::Sequence(ports));
        }
        if let Some(options) = &self.options {
            map.insert("options".into(), options.clone().into());
        }
        if let Some(credentials) = &self.credentials {
            let login = Mapping::from_iter([
                ("username".into(), credentials.username.clone().into()),
                ("password".into(), credentials.password.clone().into()),
            ]);
            map.insert("credentials".into(), Value::Mapping(login));
        }
        Value::Mapping(map)
    }
}

/// Defines `services` in the config and names them in `job_id`'s `services:`. A service of the
/// same name defined differently (at the top level or by another job's module) is an error, which
/// the caller puts in context.
pub fn add_to_job(
    config: &mut CigenConfig,
    job_id: &str,
    services: BTreeMap<String, Service>,
) -> Result<()> {
    for (name, service) in services {
        let definition = service.definition();
        match config.services.get(name.as_str()) {
            Some(existing) if *existing != definition => bail!(
                "there's already a different service named `{name}` (in the top-level `services`, or added by another job's module); give this one its own `name:`"
            ),
            Some(_) => {}
            None => {
                config.services.insert(name.clone().into(), definition);
            }
        }
        let job = config.jobs.get_mut(job_id).expect("the job being expanded");
        // GitHub compares a job's service ids without case.
        if let Some(named) = job
            .services
            .iter()
            .find(|named| named.eq_ignore_ascii_case(&name))
        {
            bail!(
                "the job names service `{named}` in its `services:` and the module adds `{name}`, which GitHub reads as the same id; remove it from `services:`, or give the module's service another `name:`"
            );
        }
        job.services.push(name);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::Job;

    fn with_services(top_level: &str, job_services: &[&str]) -> CigenConfig {
        let mut job: Job = serde_yaml::from_str("steps: [{ run: make }]").unwrap();
        job.services = job_services.iter().map(|s| s.to_string()).collect();
        CigenConfig {
            services: serde_yaml::from_str(top_level).unwrap(),
            jobs: BTreeMap::from([("a".to_string(), job.clone()), ("b".to_string(), job)]),
            ..Default::default()
        }
    }

    fn postgres(image: &str) -> BTreeMap<String, Service> {
        BTreeMap::from([(
            "postgres".to_string(),
            Service {
                image: image.into(),
                environment: BTreeMap::new(),
                ports: vec!["5432".into()],
                options: None,
                credentials: None,
            },
        )])
    }

    #[test]
    fn a_service_is_defined_once_and_named_by_each_job() {
        let mut config = with_services("{}", &[]);
        add_to_job(&mut config, "a", postgres("postgres:17")).unwrap();
        add_to_job(&mut config, "b", postgres("postgres:17")).unwrap();
        assert_eq!(
            serde_yaml::to_string(&config.services).unwrap(),
            "postgres:\n  image: postgres:17\n  ports:\n  - '5432'\n"
        );
        assert_eq!(config.jobs["a"].services, ["postgres"]);
        assert_eq!(config.jobs["b"].services, ["postgres"]);
    }

    #[test]
    fn a_different_service_of_the_same_name_is_an_error() {
        let mut config = with_services("{}", &[]);
        add_to_job(&mut config, "a", postgres("postgres:17")).unwrap();
        let error = add_to_job(&mut config, "b", postgres("postgres:16")).unwrap_err();
        assert!(
            error.to_string().contains("give this one its own `name:`"),
            "{error}"
        );

        let mut config = with_services("postgres: { image: postgres:15 }", &[]);
        let error = add_to_job(&mut config, "a", postgres("postgres:17")).unwrap_err();
        assert!(
            error.to_string().contains("already a different service"),
            "{error}"
        );
    }

    #[test]
    fn a_job_that_names_the_service_itself_is_an_error() {
        let mut config = with_services("{}", &["Postgres"]);
        let error = add_to_job(&mut config, "a", postgres("postgres:17")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("which GitHub reads as the same id"),
            "{error}"
        );
    }
}
