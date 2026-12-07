//! The services jobs run. A job's `services:` must name services the config defines at the top
//! level: a module can add a service of its own, but only to the jobs that use it, and a job that
//! named that service without the module would run the module's container while its hash
//! covered no definition at all. The services modules add are then defined and named the way
//! `generate` does it, for each provider, so a clash is a config error at the module.
use super::code::ErrorCode;
use super::error::ConfigError;
use super::layout::Document;
use super::modules::{Checked, Expanded, Instance, job_path, report};
use crate::modules::{Problem, add_to_job};
use crate::schema::CigenConfig;
use crate::schema::added_by;
use std::collections::{BTreeMap, BTreeSet};

pub fn check(config: &CigenConfig, document: &Document, checked: &Checked) -> Vec<ConfigError> {
    let mut errors = top_level_credentials(config, document);
    errors.extend(undefined(
        config,
        document,
        &checked.instances,
        &checked.expanded,
    ));
    errors.extend(clashes(
        config,
        document,
        &checked.instances,
        &checked.expanded,
    ));
    errors
}

/// A top-level service's name, and its `credentials`, checked as the `services` module's are: each provider
/// gets them as written (CircleCI as the image's `auth`), so a typo or a password in the clear
/// would reach the generated config.
fn top_level_credentials(config: &CigenConfig, document: &Document) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (name, definition) in &config.services {
        // cigen keeps a module's service that two jobs define differently under `<id>@<job>`: a
        // name written that way would stand in for that job's module service, unhashed.
        if let Some(name) = name.as_str().filter(|name| name.contains('@')) {
            let path = ["services".to_string(), name.to_string()];
            errors.push(
                document
                    .error_at(
                        ErrorCode::InvalidValue,
                        &path,
                        format!("the service name `{name}` holds an `@`, which cigen keeps for a module's service that belongs to one job"),
                    )
                    .suggest("Name it without an `@` (`postgres-b`).".to_string()),
            );
        }
        let Some(credentials) = definition.get("credentials") else {
            continue;
        };
        if let Err(error) =
            crate::modules::services::check_top_level(credentials, &config.providers)
        {
            let name = name.as_str().unwrap_or_default().to_string();
            let path = ["services".to_string(), name, "credentials".to_string()];
            errors.push(document.error_at(ErrorCode::InvalidValue, &path, error.to_string()));
        }
    }
    errors
}

/// A job's `services:` entries that name no top-level service.
fn undefined(
    config: &CigenConfig,
    document: &Document,
    instances: &[Instance],
    expanded: &[Expanded],
) -> Vec<ConfigError> {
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
    let mut reported = BTreeSet::new();
    for instance in instances {
        let id = &instance.name;
        for (index, name) in instance.job.services.iter().enumerate() {
            if config.services.contains_key(name.as_str()) {
                continue;
            }
            let from = added_by(&instance.job.template_origins, "services", name);
            let (path, message) = match from {
                Some(template) => (
                    vec![
                        "templates".to_string(),
                        template.to_string(),
                        "services".to_string(),
                    ],
                    format!(
                        "template `{template}` (extended by job `{id}`) names service `{name}`, which isn't defined under the top-level `services`"
                    ),
                ),
                None => {
                    let mut path = job_path(&instance.config_id, &instance.job);
                    path.extend(["services".to_string(), index.to_string()]);
                    (
                        path,
                        format!("service `{name}` isn't defined under the top-level `services`"),
                    )
                }
            };
            let problem = Problem::new(&[], message);
            let error = report(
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
            );
            // Each instance of a `matrix:` job names the same entry.
            if reported.insert(error.to_string()) {
                errors.push(error);
            }
        }
    }
    errors
}

/// Defines and names each module's services, for each provider, as `generate` does, and reports
/// where that fails: a different service of the same name, or one the job names itself.
fn clashes(
    config: &CigenConfig,
    document: &Document,
    instances: &[Instance],
    expanded: &[Expanded],
) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let mut reported = BTreeSet::new();
    for provider in &config.providers {
        let mut generated = config.clone();
        generated.jobs = instances
            .iter()
            .map(|instance| (instance.name.clone(), instance.job.clone()))
            .collect();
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
