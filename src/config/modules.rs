//! Checking the modules each job lists, against the registry and the project, so a mistake is a
//! config error with the job's file, the key path and the fix, before anything is generated.
use super::error::ConfigError;
use super::layout::Document;
use crate::schema::CigenConfig;
use std::collections::BTreeSet;
use std::path::Path;

pub fn check(config: &CigenConfig, document: &Document, project_root: &Path) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let Some(workflow) = &job.workflow else {
            continue;
        };
        let mut seen = BTreeSet::new();
        for (index, module) in job.modules.iter().enumerate() {
            let index = index.to_string();
            let mut path = vec![
                "workflows",
                workflow.as_str(),
                "jobs",
                id.as_str(),
                "modules",
            ];
            path.push(&index);
            let context = crate::modules::Context {
                root: project_root,
                image: &job.image,
            };
            match crate::modules::check(module, &context) {
                Ok(loaded) => {
                    let module_path = loaded.resolved()["path"].as_str().map(str::to_string);
                    if !seen.insert((module.name.clone(), module_path.clone())) {
                        let name = &module.name;
                        let error = match module_path {
                            Some(module_path) => document
                                .error_at(
                                    &path,
                                    format!("`{name}` is listed twice with `path: {module_path}`"),
                                )
                                .suggest("list a module twice only with different paths"),
                            // A module without `path` runs once per job.
                            None => document
                                .error_at(&path, format!("`{name}` is listed twice"))
                                .suggest("list it once"),
                        };
                        errors.push(error);
                    }
                }
                Err(problem) => {
                    let mut at: Vec<&str> = path.clone();
                    at.extend(problem.at.iter().map(String::as_str));
                    let error = document.error_at(&at, problem.message);
                    errors.push(match problem.suggestion {
                        Some(suggestion) => error.suggest(suggestion),
                        None => error,
                    });
                }
            }
        }
    }
    errors
}
