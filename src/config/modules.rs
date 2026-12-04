//! Checking the modules each job lists, against the registry and the project, so a mistake is a
//! config error with the job's file, the key path and the fix, before anything is generated.
//! Each module is expanded for every provider the config names, as `generate` does, so what
//! fails there fails here.
use super::error::ConfigError;
use super::layout::Document;
use crate::modules::{Context, Problem, Service};
use crate::schema::{CigenConfig, Job};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// A module that loaded and expanded for every provider, in the order `generate` applies them:
/// jobs by id, then each job's modules as listed.
pub struct Expanded {
    pub job: String,
    pub module: String,
    /// The key path of its entry in the job's `modules:`.
    pub at: Vec<String>,
    /// The services it adds, by provider.
    pub services: BTreeMap<String, BTreeMap<String, Service>>,
}

pub fn check(
    config: &CigenConfig,
    document: &Document,
    project_root: &Path,
) -> (Vec<ConfigError>, Vec<Expanded>) {
    let mut errors = Vec::new();
    let mut expanded = Vec::new();
    for (id, job) in &config.jobs {
        let mut seen = BTreeSet::new();
        for (index, module) in job.modules.iter().enumerate() {
            let mut path = job_path(id, job);
            path.extend(["modules".to_string(), index.to_string()]);
            if let Some(required) = missing_requirement(job, index) {
                errors.push(report(
                    document,
                    &path,
                    Problem::new(&[], format!("it needs the `{required}` module")).suggest(
                        format!("list `{required}` before it in the job's `modules:`"),
                    ),
                ));
                continue;
            }
            let context = Context {
                root: project_root,
                image: &job.image,
            };
            let loaded = match crate::modules::check(module, &context) {
                Ok(loaded) => loaded,
                Err(problem) => {
                    errors.push(report(document, &path, problem));
                    continue;
                }
            };
            let module_path = loaded.resolved()["path"].as_str().map(str::to_string);
            if !seen.insert((module.name.clone(), module_path.clone())) {
                let name = &module.name;
                errors.push(report(
                    document,
                    &path,
                    match module_path {
                        Some(module_path) => Problem::new(
                            &[],
                            format!("`{name}` is listed twice with `path: {module_path}`"),
                        )
                        .suggest("list a module twice only with different paths"),
                        // A module without `path` runs once per job.
                        None => Problem::new(&[], format!("`{name}` is listed twice"))
                            .suggest("list it once"),
                    },
                ));
                continue;
            }
            let mut services = BTreeMap::new();
            let mut failed = BTreeSet::new();
            for provider in &config.providers {
                match loaded.expand(provider) {
                    Ok(expansion) => {
                        services.insert(provider.clone(), expansion.services);
                    }
                    Err(error) => {
                        let problem = Problem::from_module(&[], &error);
                        if failed.insert(problem.to_string()) {
                            errors.push(report(document, &path, problem));
                        }
                    }
                }
            }
            if failed.is_empty() {
                expanded.push(Expanded {
                    job: id.clone(),
                    module: module.name.clone(),
                    at: path,
                    services,
                });
            }
        }
    }
    (errors, expanded)
}

/// The key path of a job in the document.
pub fn job_path(id: &str, job: &Job) -> Vec<String> {
    match &job.workflow {
        Some(workflow) => vec![
            "workflows".to_string(),
            workflow.clone(),
            "jobs".to_string(),
            id.to_string(),
        ],
        None => vec!["jobs".to_string(), id.to_string()],
    }
}

/// A config error for `problem`, under the entry at `path`.
pub fn report(document: &Document, path: &[String], problem: Problem) -> ConfigError {
    let mut at = path.to_vec();
    at.extend(problem.at);
    let error = document.error_at(&at, problem.message);
    match problem.suggestion {
        Some(suggestion) => error.suggest(suggestion),
        None => error,
    }
}

/// A module the one at `index` needs that the job doesn't list before it. An unknown module
/// needs nothing here: loading it reports that.
fn missing_requirement(job: &Job, index: usize) -> Option<&'static str> {
    let spec = crate::modules::spec(&job.modules[index].name).ok()?;
    spec.requires.iter().copied().find(|required| {
        !job.modules[..index]
            .iter()
            .any(|earlier| earlier.name == *required)
    })
}
