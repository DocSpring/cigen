use schemars::JsonSchema;
use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

use super::module_use::ModuleUse;
use super::step::{Artifact, Step};

/// A job, as written in a config. Unknown keys are errors; settings only one provider
/// understands go in its `github:` or `circleci:` block.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Job {
    /// Jobs that must finish first
    #[serde(default, deserialize_with = "one_or_many")]
    #[schemars(with = "OneOrMany")]
    pub needs: Vec<String>,

    /// Jobs that must succeed first (or have passed before), from which the job consumes nothing:
    /// no outputs, artifacts, caches or workspace. Generated like `needs`, and still in the
    /// job's hash, but a planned run may skip one while this job runs. Loading adds them to
    /// `needs` as well, so everything that waits on `needs` waits on them.
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[schemars(with = "OneOrMany")]
    pub after: Vec<String>,

    /// Matrix build configuration
    #[serde(default)]
    pub matrix: Option<JobMatrix>,

    /// Modules the job uses, in order: `- rust` or `- rust: { components: [clippy] }`
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<ModuleUse>,

    /// Hash only the lockfiles and toolchain pins of the toolchains this job uses: those of its
    /// modules, those in `toolchains`, and those whose commands its steps name. Overrides the
    /// top-level `narrow_inputs`. It's a statement about the job: if one of its tools starts
    /// another toolchain's tool without a step naming it (`bin/rails assets:precompile` runs
    /// `yarn`), the job skips when that toolchain's lockfile changes, unless `toolchains` lists it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrow_inputs: Option<bool>,

    /// Toolchains the job uses that no module or step of it names (a Rake task that runs
    /// `yarn`): the job hashes their lockfiles and pins, and only those of its toolchains, as
    /// with `narrow_inputs: true`. Each one of go, java, node, php, python, ruby, rust, terraform.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "listed_toolchains"
    )]
    pub toolchains: Vec<String>,

    /// Service containers, by name from the top-level `services`
    #[serde(default)]
    pub services: Vec<String>,

    /// Environment variables: text, numbers or booleans, each passed on as text
    #[serde(default, deserialize_with = "super::env::deserialize")]
    #[schemars(with = "BTreeMap<String, super::env::EnvValue>")]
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

    /// GitHub only: the platform a job runs on when cigen can't resolve its `runs-on`, which is an
    /// expression (`${{ fromJSON(vars.RUNNER || '"ubuntu-latest"') }}`): `linux`, `macos` or
    /// `windows`, optionally with `-x64` or `-arm64` (`linux-x64`). The planner then plans the job,
    /// and it can take `cigen_install`'s build, as it would with a label naming that platform.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner_platform: Option<String>,

    /// Artifacts to store
    #[serde(default)]
    pub artifacts: Vec<Artifact>,

    /// Run on every push, even when nothing the job hashes changed: it never skips on a pass,
    /// and never records one. It isn't in the job's hash, so the jobs that need it still skip
    /// on theirs. Under the planner it also runs the jobs it `needs` (not those only in its
    /// `after`). It doesn't run after a failure: a job it needs that fails still stops it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always_run: bool,

    /// `in_job` takes the job out of its workflow's planner (`skip: planner`), so it checks its
    /// own pass after it starts, as without a planner
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip: Option<super::workflow::SkipMode>,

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

    /// Whether the config wrote `image:` (set by the loader). Without it, `image` holds the
    /// default `ubuntu-latest`, and the job runs on its workflow's `runs_on` if it has one.
    #[serde(skip)]
    pub image_written: bool,

    /// Stage this job belongs to (set by the loader from its id)
    #[serde(skip)]
    pub stage: Option<String>,

    /// Digest of the job's module expansions (set when modules are expanded for generation)
    #[serde(skip)]
    pub modules_digest: Option<String>,

    /// The indices of the `steps` its modules added (set when modules are expanded for
    /// generation). Their text is cigen's own, with parameters checked as
    /// plain values, so the strict shell grammar doesn't read them (`crate::inputs::steps`).
    #[serde(skip)]
    pub module_steps: BTreeSet<usize>,

    /// The entry of a cigen `matrix:` instance (empty otherwise), which its generated hash step
    /// passes to `cigen hash --matrix`
    #[serde(skip)]
    pub matrix_entry: BTreeMap<String, String>,

    /// The name a cigen `matrix:` instance is generated as (`test-a`), set where the instance
    /// replaces its job: what its `cigen hash --runs-on` value is keyed by
    #[serde(skip)]
    pub matrix_instance: Option<String>,

    /// The cigen `matrix:` job an instance replaces in a hash step's view of the config, so the
    /// view still has every instance by name for other jobs' needs (`orchestrator::job_instances`)
    #[serde(skip)]
    #[schemars(skip)]
    pub matrix_source: Option<Box<Job>>,

    /// The job's id in the config (`build/test`), set when the core expands jobs for a provider
    /// and names them by what they're generated as (`test`, or `build_test` with `stage_prefix`)
    #[serde(skip)]
    pub config_id: Option<String>,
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

/// A string or a list of strings.
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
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

pub(crate) fn default_image() -> String {
    "ubuntu-latest".to_string()
}

/// Matrix configuration
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum JobMatrix {
    /// Standard Cartesian dimensions: { key: [v1, v2] }
    Dimensions(BTreeMap<String, Vec<MatrixScalar>>),
    /// Explicit rows: [ { key: v1 }, { key: v2 } ]
    Explicit(Vec<BTreeMap<String, MatrixScalar>>),
}

/// One matrix value: a string, a boolean or a number, kept as written so an expression compares
/// it as a provider matrix would (`!matrix.experimental` with `false` is true).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum MatrixScalar {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}

impl MatrixScalar {
    /// The value as text, as it goes into job names, steps and `cigen hash --matrix`.
    pub fn text(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::Int(value) => value.to_string(),
            Self::Float(value) => value.to_string(),
            Self::Text(value) => value.clone(),
        }
    }

    /// The value as an expression literal: a string quoted (`'it''s'`), anything else bare.
    pub fn literal(&self) -> String {
        match self {
            Self::Text(value) => format!("'{}'", value.replace('\'', "''")),
            other => other.text(),
        }
    }
}

impl From<&str> for MatrixScalar {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}

/// A `toolchains` list, which must name at least one: an empty one (`[]`, or the key alone)
/// would read as a statement and narrow nothing.
fn listed_toolchains<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<String>, D::Error> {
    let listed: Option<Vec<String>> = serde::Deserialize::deserialize(deserializer)?;
    match listed {
        Some(names) if !names.is_empty() => Ok(names),
        _ => Err(serde::de::Error::custom(
            "`toolchains` is empty: list the toolchains the job uses (`toolchains: [ruby, node]`), or remove the key",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_simple_job() {
        let yaml = r#"
modules:
  - ruby
steps:
  - run: bundle exec rspec
"#;

        let job: Job = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(job.modules.len(), 1);
        assert_eq!(job.modules[0].name, "ruby");
        assert_eq!(job.steps.len(), 1);
    }

    #[test]
    fn packages_is_no_longer_a_key() {
        let error = serde_yaml::from_str::<Job>("packages: [ruby]\n").unwrap_err();
        assert!(
            error.to_string().contains("unknown field `packages`"),
            "{error}"
        );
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
                    &vec![MatrixScalar::from("3.2"), MatrixScalar::from("3.3")]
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
