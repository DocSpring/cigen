//! A job's `services:` must name services the config defines at the top level. A module can add
//! a service of its own, but only to the jobs that use it: a job that names that service without
//! the module would run the module's container while its hash covers no definition at all.
use super::error::ConfigError;
use super::layout::Document;
use crate::modules::{Context, load};
use crate::schema::CigenConfig;
use std::collections::BTreeMap;
use std::path::Path;

pub fn check(config: &CigenConfig, document: &Document, project_root: &Path) -> Vec<ConfigError> {
    let added = added_by_modules(config, project_root);
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        for (index, name) in job.services.iter().enumerate() {
            if config.services.contains_key(name.as_str()) {
                continue;
            }
            let index = index.to_string();
            let path: Vec<&str> = match &job.workflow {
                Some(workflow) => vec!["workflows", workflow, "jobs", id, "services", &index],
                None => vec!["jobs", id, "services", &index],
            };
            let error = document.error_at(
                &path,
                format!("service `{name}` isn't defined under the top-level `services`"),
            );
            errors.push(match added.get(name) {
                Some((by, module)) if by == id => error.suggest(format!(
                    "this job's `{module}` module adds it already; remove it from `services:`"
                )),
                Some((by, module)) => error.suggest(format!(
                    "job `{by}` gets it from the `{module}` module; use the `{module}` module in this job too, or define the service under the top-level `services`"
                )),
                None => error.suggest("define it under the top-level `services`"),
            });
        }
    }
    errors
}

/// Each service name a module adds, with the first job (in id order) whose module adds it and
/// that module.
fn added_by_modules(
    config: &CigenConfig,
    project_root: &Path,
) -> BTreeMap<String, (String, String)> {
    let mut added = BTreeMap::new();
    for id in config.jobs.keys() {
        for (name, module) in module_services(config, id, project_root) {
            added.entry(name).or_insert_with(|| (id.clone(), module));
        }
    }
    added
}

/// The services `job_id`'s modules add, by name, with the module that adds each. Modules that
/// don't load are reported by the modules check.
fn module_services(
    config: &CigenConfig,
    job_id: &str,
    project_root: &Path,
) -> BTreeMap<String, String> {
    let job = &config.jobs[job_id];
    let context = Context {
        root: project_root,
        image: &job.image,
    };
    let mut services = BTreeMap::new();
    for module in &job.modules {
        let Ok(loaded) = load(module, &context) else {
            continue;
        };
        for provider in &config.providers {
            if let Ok(expansion) = loaded.expand(provider) {
                for name in expansion.services.into_keys() {
                    services.insert(name, module.name.clone());
                }
            }
        }
    }
    services
}
