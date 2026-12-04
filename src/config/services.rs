//! The services jobs run. A job's `services:` must name services the config defines at the top
//! level: a module can add a service of its own, but only to the jobs that use it, and a job that
//! named that service without the module would run the module's container while its hash
//! covered no definition at all. The services modules add are then defined and named the way
//! `generate` does it, for each provider, so a clash is a config error at the module.
use super::error::ConfigError;
use super::layout::Document;
use super::modules::{Expanded, job_path, report};
use crate::modules::{Problem, add_to_job};
use crate::schema::CigenConfig;
use std::collections::{BTreeMap, BTreeSet};

pub fn check(config: &CigenConfig, document: &Document, expanded: &[Expanded]) -> Vec<ConfigError> {
    let mut errors = undefined(config, document, expanded);
    errors.extend(clashes(config, document, expanded));
    errors
}

/// A job's `services:` entries that name no top-level service.
fn undefined(config: &CigenConfig, document: &Document, expanded: &[Expanded]) -> Vec<ConfigError> {
    // Each service name a module adds, with the first job (in id order) whose module adds it.
    let mut added: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
    for module in expanded {
        for name in module.services.values().flat_map(BTreeMap::keys) {
            added
                .entry(name.as_str())
                .or_insert((module.job.as_str(), module.module.as_str()));
        }
    }
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        for (index, name) in job.services.iter().enumerate() {
            if config.services.contains_key(name.as_str()) {
                continue;
            }
            let mut path = job_path(id, job);
            path.extend(["services".to_string(), index.to_string()]);
            let problem = Problem::new(
                &[],
                format!("service `{name}` isn't defined under the top-level `services`"),
            );
            errors.push(report(
                document,
                &path,
                match added.get(name.as_str()) {
                    Some((by, module)) if by == id => problem.suggest(format!(
                        "this job's `{module}` module adds it already; remove it from `services:`"
                    )),
                    Some((by, module)) => problem.suggest(format!(
                        "job `{by}` gets it from the `{module}` module; use the `{module}` module in this job too, or define the service under the top-level `services`"
                    )),
                    None => problem.suggest("define it under the top-level `services`"),
                },
            ));
        }
    }
    errors
}

/// Defines and names each module's services, for each provider, as `generate` does, and reports
/// where that fails: a different service of the same name, or one the job names itself.
fn clashes(config: &CigenConfig, document: &Document, expanded: &[Expanded]) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let mut reported = BTreeSet::new();
    for provider in &config.providers {
        let mut generated = config.clone();
        // Undefined names are reported above, and would only repeat here.
        for job in generated.jobs.values_mut() {
            job.services
                .retain(|name| config.services.contains_key(name.as_str()));
        }
        for module in expanded {
            let Some(services) = module.services.get(provider) else {
                continue;
            };
            if let Err(error) = add_to_job(&mut generated, &module.job, services.clone()) {
                let problem = Problem::from_module(&[], &error);
                if reported.insert((module.at.clone(), problem.to_string())) {
                    errors.push(report(document, &module.at, problem));
                }
            }
        }
    }
    errors
}
