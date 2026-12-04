use schemars::JsonSchema;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

use super::step::{Artifact, Step};

/// Package requirement for a job
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct PackageSpec {
    /// Logical package name (e.g., ruby, node)
    pub name: String,

    /// Optional package manager override
    #[serde(default)]
    pub manager: Option<String>,

    /// Directory to install or use the package manager from
    #[serde(default)]
    pub path: Option<String>,

    /// Explicit version requirement
    #[serde(default)]
    pub version: Option<String>,

    /// Preserve any additional keys for provider-specific behaviour
    #[serde(default, flatten)]
    #[schemars(with = "BTreeMap<String, serde_json::Value>")]
    pub extra: BTreeMap<String, Value>,
}

impl PackageSpec {
    pub fn from_name(name: String) -> Self {
        Self {
            name,
            manager: None,
            path: None,
            version: None,
            extra: BTreeMap::new(),
        }
    }
}

/// A job, as written in a config. Unknown keys are errors; settings only one provider
/// understands go in its `github:` or `circleci:` block.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Job {
    /// Jobs that must finish first
    #[serde(default, deserialize_with = "one_or_many")]
    #[schemars(with = "OneOrMany")]
    pub needs: Vec<String>,

    /// Matrix build configuration
    #[serde(default)]
    pub matrix: Option<JobMatrix>,

    /// Package managers to use
    #[serde(default, deserialize_with = "deserialize_packages")]
    #[schemars(with = "Packages")]
    pub packages: Vec<PackageSpec>,

    /// Service containers, by name from the top-level `services`
    #[serde(default)]
    pub services: Vec<String>,

    /// Environment variables
    #[serde(default)]
    pub env: BTreeMap<String, String>,

    /// Checkout configuration overrides (applied to the auto checkout step)
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Map<String, serde_json::Value>>")]
    pub checkout: Option<BTreeMap<String, Value>>,

    /// Job steps
    #[serde(default)]
    pub steps: Vec<Step>,

    /// What the job's result depends on: globs, or `@group` references to `input_groups`
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[schemars(with = "OneOrMany")]
    pub inputs: Vec<String>,

    /// Docker image or runner label (e.g. "rust:latest", "ubuntu-latest")
    #[serde(default = "default_image")]
    pub image: String,

    /// Artifacts to store
    #[serde(default)]
    pub artifacts: Vec<Artifact>,

    /// Keys passed untouched to the GitHub Actions job
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<serde_json::Map<String, serde_json::Value>>")]
    pub github: Option<Mapping>,

    /// Keys passed untouched to the CircleCI job
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<serde_json::Map<String, serde_json::Value>>")]
    pub circleci: Option<Mapping>,

    /// Workflow this job belongs to (set by the loader)
    #[serde(skip)]
    pub workflow: Option<String>,

    /// Stage this job belongs to (set by the loader from its id)
    #[serde(skip)]
    pub stage: Option<String>,
}

impl Job {
    /// The job's block for one provider, if it has one.
    pub fn provider_block(&self, provider: &str) -> Option<&Mapping> {
        match provider {
            "github" => self.github.as_ref(),
            "circleci" => self.circleci.as_ref(),
            _ => None,
        }
    }
}

fn deserialize_packages<'de, D>(deserializer: D) -> Result<Vec<PackageSpec>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(name)) => Ok(vec![PackageSpec::from_name(name)]),
        Some(Value::Sequence(seq)) => {
            let mut specs = Vec::new();
            for item in seq {
                specs.push(value_to_package(item).map_err(de::Error::custom)?);
            }
            Ok(specs)
        }
        Some(Value::Mapping(map)) => value_to_package(Value::Mapping(map))
            .map(|spec| vec![spec])
            .map_err(de::Error::custom),
        Some(other) => Err(de::Error::custom(format!(
            "Unsupported packages format: {other:?}"
        ))),
    }
}

fn value_to_package(value: Value) -> Result<PackageSpec, serde_yaml::Error> {
    match value {
        Value::String(name) => Ok(PackageSpec::from_name(name)),
        other => serde_yaml::from_value(other),
    }
}

/// A string or a list of strings.
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

/// A package name or spec, or a list of them (schema only: `deserialize_packages` reads it).
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum Packages {
    One(PackageRef),
    Many(Vec<PackageRef>),
}

#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum PackageRef {
    Name(String),
    Spec(PackageSpec),
}

fn one_or_many<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match Option::<OneOrMany>::deserialize(deserializer)? {
        Some(OneOrMany::One(value)) => vec![value],
        Some(OneOrMany::Many(values)) => values,
        None => Vec::new(),
    })
}

fn default_image() -> String {
    "ubuntu-latest".to_string()
}

/// Matrix configuration
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum JobMatrix {
    /// Standard Cartesian dimensions: { key: [v1, v2] }
    Dimensions(BTreeMap<String, Vec<String>>),
    /// Explicit rows: [ { key: v1 }, { key: v2 } ]
    Explicit(Vec<BTreeMap<String, String>>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_simple_job() {
        let yaml = r#"
packages:
  - ruby
steps:
  - run: bundle exec rspec
"#;

        let job: Job = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(job.packages.len(), 1);
        assert_eq!(job.packages[0].name, "ruby");
        assert_eq!(job.steps.len(), 1);
    }

    #[test]
    fn test_packages_string() {
        let yaml = r#"
packages: ruby
steps: []
"#;

        let job: Job = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(job.packages.len(), 1);
        assert_eq!(job.packages[0].name, "ruby");
    }

    #[test]
    fn test_packages_objects() {
        let yaml = r#"
packages:
  - name: node
    path: docs
  - ruby
"#;

        let job: Job = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(job.packages.len(), 2);
        assert_eq!(job.packages[0].name, "node");
        assert_eq!(job.packages[0].path.as_deref(), Some("docs"));
        assert_eq!(job.packages[1].name, "ruby");
    }

    #[test]
    fn test_job_with_matrix() {
        let yaml = r#"
matrix:
  ruby:
    - "3.2"
    - "3.3"
  arch:
    - amd64
    - arm64
"#;

        let job: Job = serde_yaml::from_str(yaml).unwrap();

        match job.matrix {
            Some(JobMatrix::Dimensions(dims)) => {
                assert_eq!(dims.len(), 2);
                assert_eq!(
                    dims.get("ruby").unwrap(),
                    &vec!["3.2".to_string(), "3.3".to_string()]
                );
            }
            _ => panic!("Expected dimensions matrix"),
        }
    }

    #[test]
    fn test_job_with_services() {
        let yaml = r#"
services:
  - postgres:15
  - redis:7
"#;

        let job: Job = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(job.services, vec!["postgres:15", "redis:7"]);
    }
}
