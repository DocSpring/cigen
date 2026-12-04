//! Modules: the setup every repo pastes (a toolchain, a dependency install, a cache), listed
//! under a job's `modules:` and expanded into ordinary steps before a provider sees the job.
//!
//! Each module lives in its own directory with its docs (`README.md`) and agent skill
//! (`SKILL.md`), and is registered in [`REGISTRY`], which is the catalogue. A module's resolved
//! parameters and its expansion for every provider go into the job's hash ([`for_job`]), so a
//! module change that changes what a job runs reruns it.

pub mod catalogue;
mod expand;
pub mod rust;
mod shell;

pub use expand::{JobModules, expand_jobs, for_job};

use crate::schema::{ModuleUse, Step};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_yaml::{Mapping, Value};
use std::path::Path;

/// Every module, in the order the catalogue lists them.
pub const REGISTRY: &[ModuleSpec] = &[rust::SPEC];

/// What the catalogue knows about a module.
pub struct ModuleSpec {
    pub name: &'static str,
    pub summary: &'static str,
    /// The toolchain family whose pins and lockfiles the module contributes.
    pub family: &'static str,
    pub providers: &'static [&'static str],
    pub parameters: &'static [Parameter],
    pub readme: &'static str,
    pub skill: &'static str,
    /// Validates the parameters against the project and returns the configured module.
    pub load: fn(&Mapping, &Path) -> Result<Box<dyn Module>>,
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
}

/// The steps a module adds to a job: `before` its own steps and `after` them.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Expansion {
    pub before: Vec<Step>,
    pub after: Vec<Step>,
}

/// The module registered as `name`, or an error naming the closest one.
pub fn spec(name: &str) -> Result<&'static ModuleSpec> {
    if let Some(spec) = REGISTRY.iter().find(|spec| spec.name == name) {
        return Ok(spec);
    }
    let names: Vec<&str> = REGISTRY.iter().map(|spec| spec.name).collect();
    match closest(name, &names) {
        Some(candidate) => bail!("there's no module named `{name}`: did you mean `{candidate}`?"),
        None => bail!(
            "there's no module named `{name}` (modules: {})",
            quoted(&names)
        ),
    }
}

/// Configures the module a job lists, checking its parameters first.
pub fn load(module: &ModuleUse, project_root: &Path) -> Result<Box<dyn Module>> {
    let spec = spec(&module.name)?;
    let names: Vec<&str> = spec.parameters.iter().map(|p| p.name).collect();
    for key in module.params.keys() {
        let Value::String(key) = key else {
            bail!(
                "parameter names are strings (parameters: {})",
                quoted(&names)
            );
        };
        if !names.contains(&key.as_str()) {
            match closest(key, &names) {
                Some(candidate) => {
                    bail!("unknown parameter `{key}`: did you mean `{candidate}`?")
                }
                None => bail!("unknown parameter `{key}` (parameters: {})", quoted(&names)),
            }
        }
    }
    (spec.load)(&module.params, project_root)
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
    if !project_root.join(&normalized).is_dir() {
        bail!("`path: {normalized}` isn't a directory in the project");
    }
    Ok(normalized)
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
mod tests {
    use super::*;

    fn module(yaml: &str) -> ModuleUse {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn an_unknown_module_names_the_closest() {
        let error = spec("rsut").err().unwrap().to_string();
        assert!(error.contains("did you mean `rust`?"), "{error}");
        let error = spec("elixir").err().unwrap().to_string();
        assert!(error.contains("modules: `rust`"), "{error}");
    }

    #[test]
    fn an_unknown_parameter_names_the_closest() {
        let dir = tempfile::tempdir().unwrap();
        let error = load(&module("rust: { component: [clippy] }"), dir.path())
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("did you mean `components`?"), "{error}");
    }

    #[test]
    fn paths_stay_inside_the_project() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("docs")).unwrap();
        assert_eq!(module_path(".", dir.path()).unwrap(), ".");
        assert_eq!(module_path("./docs/", dir.path()).unwrap(), "docs");
        assert!(module_path("../x", dir.path()).is_err());
        assert!(module_path("missing", dir.path()).is_err());
        assert!(module_path("docs;rm", dir.path()).is_err());
    }
}
