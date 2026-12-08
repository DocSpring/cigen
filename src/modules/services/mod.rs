//! The `services` module: Postgres, Redis and MySQL as service containers with health checks,
//! and the variables a job connects to them with.
mod credentials;
pub use credentials::{check_top_level, hashed_job};
mod database_url;
mod expand;
mod kinds;
#[cfg(test)]
mod tests;

use super::{Context, Expansion, Module, ModuleSpec, Parameter};
use anyhow::{Context as _, Result, bail};
use kinds::{KINDS, Kind};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;
use std::path::Path;

const SERVICE: &str = "a version (the official image's tag), or `{ version | image, name, env, credentials, port, variables }`";

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "services",
    summary: "Runs Postgres, Redis or MySQL beside the job as service containers, waits until each is ready, and sets the variables the job connects with.",
    family: "",
    providers: &["circleci", "github"],
    requires: &[],
    parameters: &[
        Parameter {
            name: "postgres",
            default: "none",
            meaning: SERVICE,
        },
        Parameter {
            name: "redis",
            default: "none",
            meaning: SERVICE,
        },
        Parameter {
            name: "mysql",
            default: "none",
            meaning: SERVICE,
        },
        Parameter {
            name: "database_url",
            default: "DATABASE_URL",
            meaning: "the variable the database's URL goes in, or `false` for none (Rails' parallel tests name a database per worker)",
        },
    ],
    readme: include_str!("README.md"),
    skill: include_str!("SKILL.md"),
    load,
};

/// One configured service container.
struct Configured {
    kind: &'static Kind,
    /// The service's id: its host name in a GitHub container job.
    name: String,
    image: String,
    /// The defaults with `env` over them.
    env: BTreeMap<String, String>,
    /// The registry login that pulls `image`, if it's private.
    credentials: Option<super::Credentials>,
    /// `port: default`: on the runner the service is at its own port (`6379`), not at a free
    /// one Docker picks, for a suite that connects to `localhost:6379` whatever is set.
    default_port: bool,
    /// `variables: false`: the job gets none of the service's connection variables.
    variables: bool,
}

struct Services {
    services: Vec<Configured>,
    /// Whether the job runs in a container image, which CircleCI runs services beside.
    has_image: bool,
    /// The variable the one database's URL goes in; `None` sets none.
    database_url: Option<String>,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    let mut services: Vec<Configured> = Vec::new();
    for kind in KINDS {
        let Some(value) = params.get(kind.name) else {
            continue;
        };
        let configured = configure(kind, value).with_context(|| format!("`{}`", kind.name))?;
        // GitHub compares service ids without case, so `db` and `DB` are one name.
        if let Some(other) = services
            .iter()
            .find(|other| other.name.eq_ignore_ascii_case(&configured.name))
        {
            let (first, second) = (other.kind.name, kind.name);
            if other.name == configured.name {
                bail!(
                    "`{first}` and `{second}` are both named `{}`; give one another `name:`",
                    configured.name
                );
            }
            bail!(
                "`{first}` is named `{}` and `{second}` `{}`, which GitHub reads as one service id (it ignores case); give one another `name:`",
                other.name,
                configured.name
            );
        }
        services.push(configured);
    }
    if services.is_empty() {
        bail!(
            "list at least one service, such as `services: {{ postgres: \"17\" }}`; it runs {}",
            KINDS
                .iter()
                .map(|kind| format!("`{}`", kind.name))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(Box::new(Services {
        has_image: !is_runner_label(context.image),
        database_url: database_url::database_url(params.get("database_url"), &services)
            .context("`database_url`")?,
        services,
    }))
}

fn configure(kind: &'static Kind, value: &Value) -> Result<Configured> {
    let mut settings = match value {
        Value::Mapping(settings) => settings.clone(),
        version => Mapping::from_iter([("version".into(), version.clone())]),
    };
    for key in settings.keys() {
        let key = key.as_str().unwrap_or_default();
        if ![
            "version",
            "image",
            "name",
            "env",
            "credentials",
            "port",
            "variables",
        ]
        .contains(&key)
        {
            bail!(
                "unknown setting `{key}`; a service takes `version`, `image`, `name`, `env`, `credentials`, `port` and `variables`"
            );
        }
    }
    let version = settings.remove("version").map(version_tag).transpose()?;
    let image = match (version, settings.remove("image")) {
        (Some(version), None) => format!("{}:{version}", kind.image),
        (None, Some(Value::String(image))) => {
            if image.is_empty() || image.contains(char::is_whitespace) {
                bail!(
                    "`image: {image}` isn't an image reference, such as `{}:17@sha256:<digest>`",
                    kind.image
                );
            }
            image
        }
        (None, Some(_)) => bail!(
            "`image` must be an image reference, such as `{}:17`",
            kind.image
        ),
        (Some(_), Some(_)) => bail!("set `version` or `image`, not both"),
        // A default would be a moving tag that changes without changing the job's hash.
        (None, None) => bail!(
            "needs a `version` (`{}: \"17\"`) or an `image`; cigen doesn't pick one, since a tag it picked could move without the job rerunning",
            kind.name
        ),
    };
    let name = match settings.remove("name") {
        None => kind.name.to_string(),
        Some(Value::String(name)) if service_id(&name) => name,
        Some(name) => bail!(
            "`name: {}` must start with a letter or `_` and hold only letters, digits, `_` and `-`",
            scalar_text(&name)
        ),
    };
    let mut env: BTreeMap<String, String> = kind
        .defaults
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    match settings.remove("env") {
        None => {}
        Some(Value::Mapping(extra)) => {
            for (key, value) in extra {
                let key = key.as_str().filter(|key| env_name(key));
                let Some(key) = key else {
                    bail!("`env` keys must be variable names, such as `POSTGRES_DB`");
                };
                let value = match value {
                    Value::String(value) => value,
                    Value::Number(_) | Value::Bool(_) => scalar_text(&value),
                    _ => bail!("`env.{key}` must be a string"),
                };
                env.insert(key.to_string(), value);
            }
        }
        Some(_) => bail!("`env` must map variable names to values"),
    }
    // Check the connection variables now, so `cigen validate` reports a bad credential.
    kind.exports(&env, "host", "1", &str::to_string)?;
    let credentials = settings
        .remove("credentials")
        .map(|value| credentials::parse(&value))
        .transpose()?;
    let default_port = match settings.remove("port") {
        None => false,
        Some(Value::String(port)) if port == "default" => true,
        Some(port) => bail!(
            "`port: {}` must be `default` (the service's own port, {}, on the runner too); without it Docker picks a free port",
            scalar_text(&port),
            kind.port
        ),
    };
    let variables = match settings.remove("variables") {
        None => true,
        Some(Value::Bool(variables)) => variables,
        Some(other) => bail!(
            "`variables: {}` must be `false` (the job gets none of the service's connection variables) or `true`",
            scalar_text(&other)
        ),
    };
    Ok(Configured {
        kind,
        name,
        image,
        env,
        credentials,
        default_port,
        variables,
    })
}

/// A tag from `version`: a string, or a whole number. `16.10` as a YAML number would be read
/// as 16.1, so a decimal must be quoted.
fn version_tag(value: Value) -> Result<String> {
    let tag = match &value {
        Value::String(tag) => tag.clone(),
        Value::Number(number) if number.is_u64() => number.to_string(),
        Value::Number(number) => {
            bail!("`version: {number}` must be quoted (`\"{number}\"`), or YAML may change it")
        }
        _ => bail!("`version` must be a tag, such as \"17\""),
    };
    let valid = !tag.is_empty()
        && tag.len() <= 128
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !valid {
        if tag.contains("${{") {
            bail!(
                "`version: {tag}` isn't a value cigen knows: a version may come from the job's own `matrix:` (`${{{{ matrix.postgres }}}}`), which cigen expands, not from GitHub's `strategy.matrix` or another expression (with `cigen hash --job`, pass `--matrix`)"
            );
        }
        bail!("`version: {tag}` isn't an image tag; to pin a digest, set `image:` instead");
    }
    Ok(tag)
}

/// A job's `image` is a runner label (the default `ubuntu-latest`, `macos-15` or
/// `depot-ubuntu-24.04`) rather than a container image when it's empty, or isn't an expression and
/// isn't a container image as the GitHub provider reads it.
fn is_runner_label(image: &str) -> bool {
    let image = image.trim();
    image.is_empty() || (!image.starts_with("${{") && !crate::schema::is_container_image(image))
}

fn service_id(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

fn env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn scalar_text(value: &Value) -> String {
    serde_yaml::to_string(value)
        .unwrap_or_default()
        .trim_end()
        .to_string()
}

impl Module for Services {
    fn resolved(&self) -> serde_json::Value {
        let services: serde_json::Map<String, serde_json::Value> = self
            .services
            .iter()
            .map(|service| {
                let resolved = serde_json::json!({
                    "name": service.name,
                    "image": service.image,
                    "env": service.env,
                    "port": if service.default_port { "default" } else { "free" },
                    "variables": service.variables,
                });
                (service.kind.name.to_string(), resolved)
            })
            .collect();
        serde_json::Value::Object(services)
    }

    fn inputs(&self) -> Vec<String> {
        Vec::new()
    }

    /// Each service's image, resolved to the digest its tag points to, so a job reruns when
    /// `postgres:17` moves to a new image.
    fn floating(
        &self,
        _root: &Path,
        _providers: &[String],
    ) -> Result<Vec<crate::hashing::floating::FloatingPin>> {
        Ok(self
            .services
            .iter()
            .map(|service| crate::hashing::floating::FloatingPin::image(service.image.clone()))
            .collect())
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        for service in &self.services {
            if let Some(login) = &service.credentials {
                credentials::check(login, provider)
                    .with_context(|| format!("`{}`'s `credentials`", service.kind.name))?;
            }
        }
        match provider {
            "github" => self.github(),
            "circleci" => self.circleci(),
            other => {
                bail!("the services module supports GitHub Actions and CircleCI, not `{other}`")
            }
        }
    }
}
