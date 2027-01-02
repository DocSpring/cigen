//! Checking the modules each job lists, against the registry and the project, so a mistake is a
//! config error with the job's file, the key path and the fix, before anything is generated.
//! Each module is expanded for every provider the config names, as `generate` does, so what
//! fails there fails here. A `matrix:` job is checked once per instance, with the entry's values
//! in its module parameters.
use super::error::ConfigError;
use super::layout::Document;
use crate::modules::{Context, Problem, Service};
use crate::orchestrator::job_instances;
use crate::schema::{CigenConfig, Job};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// A job as `generate` expands it: the job as written, or one instance of its `matrix:`.
pub struct Instance {
    /// The job's id in the config, whose key path errors point at
    pub config_id: String,
    /// What it's generated as: the config id, or the instance's name (`test-stable`)
    pub name: String,
    pub job: Job,
}

/// A module that loaded and expanded for every provider, in the order `generate` applies them:
/// jobs by id, then each job's modules as listed.
pub struct Expanded {
    /// The instance's name
    pub job: String,
    pub module: String,
    /// The key path of its entry in the job's `modules:`.
    pub at: Vec<String>,
    /// The services it adds, by provider.
    pub services: BTreeMap<String, BTreeMap<String, Service>>,
}

pub struct Checked {
    pub errors: Vec<ConfigError>,
    pub instances: Vec<Instance>,
    pub expanded: Vec<Expanded>,
}

/// With `for_hash`, a module that needs a file git can't give (`Problem::unreadable`) isn't a
/// config error: the hash expands it again, and makes the job's hash a value used once.
pub fn check(
    config: &CigenConfig,
    document: &Document,
    project_root: &Path,
    for_hash: bool,
) -> Checked {
    let mut checked = Checked {
        errors: Vec::new(),
        instances: Vec::new(),
        expanded: Vec::new(),
    };
    for (id, job) in &config.jobs {
        let instances = if job.matrix.is_none() {
            vec![Instance {
                config_id: id.clone(),
                name: id.clone(),
                job: job.clone(),
            }]
        } else {
            match job_instances(config, id) {
                Ok(instances) => instances
                    .into_iter()
                    .map(|instance| Instance {
                        config_id: id.clone(),
                        name: instance.instance_id,
                        job: instance.job,
                    })
                    .collect(),
                Err(error) => {
                    checked.errors.push(report(
                        document,
                        &job_path(id, job),
                        Problem::from_module(&[], &error),
                    ));
                    continue;
                }
            }
        };
        // One mistake every instance makes is reported once.
        let mut reported = BTreeSet::new();
        for instance in instances {
            let errors = check_instance(
                config,
                document,
                project_root,
                &instance,
                for_hash,
                &mut checked,
            );
            for error in errors {
                if reported.insert(error.to_string()) {
                    checked.errors.push(error);
                }
            }
            checked.instances.push(instance);
        }
    }
    checked
}

/// Checks and expands one instance's modules, recording those that expand in `checked`.
fn check_instance(
    config: &CigenConfig,
    document: &Document,
    project_root: &Path,
    instance: &Instance,
    for_hash: bool,
    checked: &mut Checked,
) -> Vec<ConfigError> {
    let job = &instance.job;
    let mut errors = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, module) in job.modules.iter().enumerate() {
        let mut path = job_path(&instance.config_id, job);
        path.extend(["modules".to_string(), index.to_string()]);
        if let Some(required) = missing_requirement(job, index) {
            errors.push(report(
                document,
                &path,
                Problem::new(&[], format!("it needs the `{required}` module")).suggest(format!(
                    "list `{required}` before it in the job's `modules:`"
                )),
            ));
            continue;
        }
        let context = Context {
            root: project_root,
            image: &job.image,
            job: &instance.name,
            // Checking a module doesn't depend on its job's hash step.
            hashed: false,
            env: crate::modules::job_env(config, job),
            default_branch: config.default_branch(),
        };
        let loaded = match crate::modules::check(module, &context) {
            Ok(loaded) => loaded,
            Err(problem) if for_hash && problem.unreadable => continue,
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
        let mut failed = false;
        for provider in &config.providers {
            match loaded.expand(provider) {
                Ok(expansion) => {
                    services.insert(provider.clone(), expansion.services);
                }
                Err(error) => {
                    failed = true;
                    let problem = Problem::from_module(&[], &error);
                    if !(for_hash && problem.unreadable) {
                        errors.push(report(document, &path, problem));
                    }
                }
            }
        }
        if !failed {
            checked.expanded.push(Expanded {
                job: instance.name.clone(),
                module: module.name.clone(),
                at: path,
                services,
            });
        }
    }
    errors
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
    let error = document.error_at(problem.code, &at, problem.message);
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
