//! A job's `toolchains`: each must name a toolchain family cigen knows.
use super::error::ConfigError;
use super::suggest;
use crate::inputs::FAMILIES;
use crate::schema::CigenConfig;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let names: Vec<&str> = FAMILIES.iter().map(|family| family.name).collect();
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for (index, name) in job.toolchains.iter().enumerate() {
            if names.contains(&name.as_str()) {
                continue;
            }
            let at = index.to_string();
            let error = ConfigError::new(format!(
                "job `{id}` lists the toolchain `{name}`, which cigen doesn't know"
            ))
            .at(&["workflows", workflow, "jobs", id, "toolchains", &at]);
            errors.push(match suggest::closest(name, &names) {
                Some(close) => error.suggest(format!("did you mean `{close}`?")),
                None => error.suggest(format!("Use one of: {}.", names.join(", "))),
            });
        }
    }
    errors
}
