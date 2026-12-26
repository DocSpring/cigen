//! Job templates: the settings several jobs share, which a job takes with `extends:`. The
//! loader merges them into each job before reading it (`crate::config::templates`), so this
//! type only describes a template's shape for the schema, and where a merged value came from.

use schemars::JsonSchema;
use serde::Serialize;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

use super::job::OneOrMany;
use super::module_use::ModuleUse;
use super::step::Artifact;

/// A job template: the job settings it shares. `needs`, `matrix` and `steps` stay in each job.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("minProperties" = 1))]
#[allow(dead_code)]
pub struct JobTemplate {
    /// Environment variables, merged by name: a job's own (or a later template's) value wins
    #[schemars(with = "Option<BTreeMap<String, super::env::EnvValue>>")]
    env: Option<BTreeMap<String, String>>,
    /// Keys passed to the GitHub Actions job, merged by key
    #[schemars(with = "Option<BTreeMap<String, super::passed_on::PassedOnValue>>")]
    github: Option<Mapping>,
    /// Keys passed to the CircleCI job, merged by key
    #[schemars(with = "Option<BTreeMap<String, super::passed_on::PassedOnValue>>")]
    circleci: Option<Mapping>,
    /// Checkout overrides, merged by key
    #[schemars(with = "Option<BTreeMap<String, super::passed_on::PassedOnValue>>")]
    checkout: Option<BTreeMap<String, serde_json::Value>>,
    /// Inputs every job that extends it hashes, added to the job's own
    #[schemars(with = "Option<OneOrMany>")]
    inputs: Option<Value>,
    /// Service containers, added to the job's own
    services: Option<Vec<String>>,
    /// Jobs it runs after, added to the job's own
    #[schemars(with = "Option<OneOrMany>")]
    after: Option<Value>,
    /// The image or runner label, which the job's own replaces
    #[serde(default)]
    #[schemars(transform = no_default)]
    image: String,
    /// GitHub only: the platform when `runs-on` is an expression
    #[serde(default)]
    #[schemars(transform = no_default)]
    runner_platform: String,
    /// Modules: set in one place only (the template or the job)
    modules: Option<Vec<ModuleUse>>,
    /// Artifacts: set in one place only (the template or the job)
    artifacts: Option<Vec<Artifact>>,
    /// The steps that run when the job skips: set in one place only (the template or the job)
    when_skipped: Option<super::WhenSkipped>,
    /// The toolchains whose root lockfiles and pins the job hashes, which the job's own
    /// replaces. `cigen validate` refuses a job whose steps run a toolchain the list leaves out.
    /// `none` hashes no toolchain's
    #[schemars(with = "Option<super::job::ToolchainsSchema>")]
    toolchains: Option<Vec<String>>,
    /// Run on every push
    #[serde(default)]
    #[schemars(transform = no_default)]
    always_run: bool,
    /// `in_job` takes the job out of its workflow's planner; `false` says a job without `inputs`
    /// runs on every commit on purpose
    #[serde(default)]
    #[schemars(with = "super::job_skip::JobSkip", transform = no_default)]
    skip: Option<super::workflow::SkipMode>,
}

/// `#[serde(default)]` keeps a key optional without allowing null, and schemars shows the type's
/// default, which a template doesn't have: it takes the job's.
fn no_default(schema: &mut schemars::Schema) {
    schema.remove("default");
}

/// A job setting a template touched: its value, where it came from, and the value it replaced.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TemplateOrigin {
    /// The setting: `image`, `env.RAILS_ENV`, `inputs`
    pub key: String,
    /// Its value, as compact JSON
    pub value: String,
    /// Where the value came from: `template rspec`, or `the job`
    pub from: String,
    /// The value it replaced, and where that came from
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaced: Option<Replaced>,
}

/// A value an override replaced.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Replaced {
    pub value: String,
    pub from: String,
}

/// The template that added `item` to the list `key` (`services`, `inputs`), if one did, so an
/// error about the item can point at the template rather than the job.
pub fn added_by<'a>(origins: &'a [TemplateOrigin], key: &str, item: &str) -> Option<&'a str> {
    let shown = serde_json::to_string(item).ok()?;
    origins
        .iter()
        .find(|origin| origin.key == key && origin.value == shown)
        .and_then(|origin| origin.from.strip_prefix("template "))
}
