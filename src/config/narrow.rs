//! A job's `toolchains` must name toolchains cigen knows (`crate::inputs::families`): a name it
//! doesn't know would add nothing to the job's hash while reading as if it did.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::inputs::narrow::names;
use crate::schema::CigenConfig;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for (index, name) in job.toolchains.iter().enumerate() {
            let repeated = job.toolchains[..index].contains(name);
            let index = index.to_string();
            if repeated {
                errors.push(
                    ConfigError::new(
                        ErrorCode::InvalidValue,
                        format!("job `{id}` lists the toolchain `{name}` twice"),
                    )
                    .at(&["workflows", workflow, "jobs", id, "toolchains", &index])
                    .suggest("Remove one of them."),
                );
            }
            if names().contains(&name.as_str()) {
                continue;
            }
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidValue,
                    format!("job `{id}` lists the toolchain `{name}`, which cigen doesn't know"),
                )
                .at(&["workflows", workflow, "jobs", id, "toolchains", &index])
                .suggest(format!(
                    "Use one of {}. For another tool's lockfile, add the file to the job's `inputs`.",
                    names().join(", ")
                )),
            );
        }
        if job.narrow_inputs == Some(false) && !job.toolchains.is_empty() {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidValue,
                    format!("job `{id}` sets `narrow_inputs: false` and lists `toolchains`, which only a narrowed job uses"),
                )
                .at(&["workflows", workflow, "jobs", id, "toolchains"])
                .suggest("Remove `narrow_inputs: false` to hash only those toolchains' files, or remove `toolchains` to keep every toolchain's."),
            );
        }
    }
    errors
}
