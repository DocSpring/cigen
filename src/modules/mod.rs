//! Modules: the setup every repo pastes (a toolchain, a dependency install, a cache), listed
//! under a job's `modules:` and expanded into ordinary steps before a provider sees the job.
//!
//! Each module lives in its own directory with its docs (`README.md`) and agent skill
//! (`SKILL.md`), and is registered in [`REGISTRY`], which is the catalogue. A module's resolved
//! parameters and its expansion for every provider go into the job's hash ([`for_job`]), so a
//! module change that changes what a job runs reruns it.

pub mod catalogue;
mod expand;
pub mod go;
pub mod kache;
pub mod lockfile_note;
pub mod node;
mod paths;
#[cfg(test)]
mod plain_parameters;
pub mod playwright;
mod problem;
pub mod python;
pub mod ruby;
pub mod rust;
mod service;
pub mod services;
pub(crate) mod shell;
mod steps;
mod versions;

pub use expand::{JobModules, expand_jobs, for_job, missing_lockfiles};
pub use problem::Problem;
pub use service::{Credentials, Service, add_to_job, service_id};

use crate::schema::{ModuleUse, Step};
use anyhow::{Context as _, Result, bail};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// Every module, in the order the catalogue lists them.
pub const REGISTRY: &[ModuleSpec] = &[
    go::SPEC,
    kache::SPEC,
    node::SPEC,
    playwright::SPEC,
    python::SPEC,
    ruby::SPEC,
    rust::SPEC,
    services::SPEC,
];

/// What the catalogue knows about a module.
pub struct ModuleSpec {
    pub name: &'static str,
    pub summary: &'static str,
    /// The toolchain family whose pins and lockfiles the module contributes, or empty.
    pub family: &'static str,
    pub providers: &'static [&'static str],
    /// Modules the job must list before this one, because its steps use what they set up.
    pub requires: &'static [&'static str],
    pub parameters: &'static [Parameter],
    pub readme: &'static str,
    pub skill: &'static str,
    /// Validates the parameters against the project and job and returns the configured module.
    pub load: fn(&Mapping, &Context) -> Result<Box<dyn Module>>,
}

/// What a module can see when it's configured: the project and the job that lists it.
pub struct Context<'a> {
    pub root: &'a Path,
    /// The job's `image`: a container image or a runner label.
    pub image: &'a str,
    /// The name the job is generated as (a matrix instance's own name), for keys that must
    /// differ from job to job.
    pub job: &'a str,
    /// Whether the job, generated for GitHub, has a hash step (`steps.compute_hash`, from its
    /// skip flow or the planner), whose outputs a module's steps can read.
    pub hashed: bool,
    /// The variables the job sets in its `env:`, then those each of its steps sets, as written.
    pub env: Vec<(&'a str, &'a str)>,
}

impl<'a> Context<'a> {
    /// A context for a job with no image of its own (tests).
    pub fn project(root: &'a Path) -> Self {
        Self {
            root,
            image: "",
            job: "test",
            hashed: false,
            env: Vec::new(),
        }
    }
}

/// The variables `job` sets in its `env:`, then those each of its steps sets, for
/// [`Context::env`].
pub fn job_env(job: &crate::schema::Job) -> Vec<(&str, &str)> {
    let mut env: Vec<(&str, &str)> = job
        .env
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    for step in &job.steps {
        let crate::schema::Step::Run(step) = step else {
            continue;
        };
        let options = match &step.run {
            crate::schema::RunCommand::Options(options) => Some(&options.env),
            crate::schema::RunCommand::Command(_) => None,
        };
        for vars in std::iter::once(&step.env).chain(options) {
            env.extend(
                vars.iter()
                    .map(|(name, value)| (name.as_str(), value.as_str())),
            );
        }
    }
    env
}

/// One parameter, as documented in the module's README and named in its errors.
pub struct Parameter {
    pub name: &'static str,
    pub default: &'static str,
    pub meaning: &'static str,
}

/// A module configured for one job.
pub trait Module {
    /// The parameters after defaults and detection, as hashed. Includes `path`.
    fn resolved(&self) -> serde_json::Value;
    /// Patterns (relative to the project root) of the files the job's result depends on.
    fn inputs(&self) -> Vec<String>;
    /// The steps the module adds for `provider`.
    fn expand(&self, provider: &str) -> Result<Expansion>;
    /// Pins that name a moving target (`toolchain: stable`), which the hash resolves to what
    /// they name at `root` now (see `crate::hashing::floating`), for a config that generates
    /// for `providers`.
    fn floating(
        &self,
        _root: &Path,
        _providers: &[String],
    ) -> Result<Vec<crate::hashing::floating::FloatingPin>> {
        Ok(Vec::new())
    }
    /// The lockfile the module's package manager would read, when the project doesn't have it
    /// (`root` is the project root). Only a note: the hash is the same either way.
    fn missing_lockfile(&self, _root: &Path) -> Option<lockfile_note::MissingLockfile> {
        None
    }
}

/// What a module adds to a job: steps `before` its own steps and `after` them, and service
/// containers by name.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Expansion {
    pub before: Vec<Step>,
    pub after: Vec<Step>,
    /// Left out of the hash entry when empty, so modules without services hash as before.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub services: BTreeMap<String, Service>,
    /// Keys the module sets on the GitHub job itself (kache's `environment`), refused if the
    /// job's own `github:` sets them. Left out of the hash entry when empty, like `services`.
    #[serde(skip_serializing_if = "serde_yaml::Mapping::is_empty")]
    pub github_job: serde_yaml::Mapping,
}

/// The module registered as `name`, or an error naming the closest one.
pub fn spec(name: &str) -> Result<&'static ModuleSpec> {
    find(name).map_err(|problem| anyhow::anyhow!("{problem}"))
}

/// The module registered as `name`, or the problem, with the closest name as its suggestion.
pub fn find(name: &str) -> std::result::Result<&'static ModuleSpec, Problem> {
    if let Some(spec) = REGISTRY.iter().find(|spec| spec.name == name) {
        return Ok(spec);
    }
    let names: Vec<&str> = REGISTRY.iter().map(|spec| spec.name).collect();
    let problem = Problem::new(&[], format!("there's no module named `{name}`"))
        .with_code(crate::config::ErrorCode::UnknownModule);
    Err(match closest(name, &names) {
        Some(candidate) => problem.suggest(format!("did you mean `{candidate}`?")),
        None => problem.suggest(format!("the modules are {}", quoted(&names))),
    })
}

/// Configures the module a job lists, checking its parameters first.
pub fn load(module: &ModuleUse, context: &Context) -> Result<Box<dyn Module>> {
    check(module, context).map_err(|problem| match problem.unreadable {
        // Kept as the type, so hashing makes the hash a value used once.
        true => crate::tree::Unreadable::message(problem.to_string()).into(),
        false => anyhow::anyhow!("{problem}"),
    })
}

/// Configures the module a job lists, or says what's wrong and where under its entry.
pub fn check(
    module: &ModuleUse,
    context: &Context,
) -> std::result::Result<Box<dyn Module>, Problem> {
    let spec = find(&module.name)?;
    let name = module.name.as_str();
    let names: Vec<&str> = spec.parameters.iter().map(|p| p.name).collect();
    for key in module.params.keys() {
        let Value::String(key) = key else {
            return Err(Problem::new(&[name], "parameter names are strings")
                .suggest(format!("the parameters are {}", quoted(&names))));
        };
        if !names.contains(&key.as_str()) {
            let problem = Problem::new(&[name, key], format!("unknown parameter `{key}`"))
                .with_code(crate::config::ErrorCode::UnknownModuleParameter);
            return Err(match closest(key, &names) {
                Some(candidate) => problem.suggest(format!("did you mean `{candidate}`?")),
                None => problem.suggest(format!("the parameters are {}", quoted(&names))),
            });
        }
    }
    // A bare `- rust` has no parameters to point at; its errors belong to the entry.
    let at: &[&str] = if module.params.is_empty() {
        &[]
    } else {
        &[name]
    };
    (spec.load)(&module.params, context).map_err(|error| Problem::from_module(at, &error))
}

/// Parses a module's parameters into its own type, with serde's error explained.
pub fn parse_params<T: DeserializeOwned>(params: &Mapping) -> Result<T> {
    serde_yaml::from_value(Value::Mapping(params.clone()))
        .map_err(|error| {
            let explained = crate::config::suggest::explain(&error.to_string());
            match explained.suggestion {
                Some(suggestion) => anyhow::anyhow!("{}: {suggestion}", explained.message),
                None => anyhow::anyhow!(explained.message),
            }
        })
        .context("invalid parameters")
}

/// A module's `path`: a directory inside the project, as `.` or `a/b`. It goes into shell
/// commands, so only plain path characters are allowed.
pub fn module_path(path: &str, project_root: &Path) -> Result<String> {
    let normalized = match crate::inputs::project_path(path) {
        Some(relative) => relative,
        None if path.trim_start_matches("./").is_empty() || path == "." => ".".to_string(),
        None => {
            bail!("`path: {path}` must be a directory inside the project, such as `.` or `docs`")
        }
    };
    shell::check_token("path", &normalized, "/")?;
    if !crate::tree::is_dir(project_root, Path::new(&normalized))? {
        if let Some(error) = in_unchecked_submodule(project_root, &normalized) {
            return Err(error);
        }
        bail!("`path: {normalized}` isn't a directory in the project");
    }
    Ok(normalized)
}

/// The error for a module whose `path` is inside a submodule that isn't checked out, so its
/// manifest and lockfile can't be read: hashing needs submodules checked out first.
pub fn in_unchecked_submodule(project_root: &Path, path: &str) -> Option<anyhow::Error> {
    let submodule = crate::pathspec::unchecked_submodule(project_root, path)?;
    Some(anyhow::anyhow!(
        "`path: {path}` is inside the submodule `{submodule}`, which isn't checked out: check submodules out before the hash step (`submodules: true` on `actions/checkout`)"
    ))
}

/// `file` inside the module's `path`, relative to the project root.
pub fn in_path(path: &str, file: &str) -> String {
    if path == "." {
        file.to_string()
    } else {
        format!("{path}/{file}")
    }
}

fn closest<'a>(name: &str, candidates: &[&'a str]) -> Option<&'a str> {
    candidates
        .iter()
        .map(|candidate| (strsim::jaro_winkler(name, candidate), *candidate))
        .filter(|(score, _)| *score > 0.8)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, candidate)| candidate)
}

fn quoted(names: &[&str]) -> String {
    names
        .iter()
        .map(|name| format!("`{name}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests;
