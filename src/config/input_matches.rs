//! A job's input glob with a `\` that matches no files is refused when the config loads, with
//! the project at hand: `src\*.rs` or `docs\[guide]` is almost always a Windows path, and as glob
//! escapes they match nothing, so the job would skip whatever changed (`pathspec::check_matched`).
use super::{ConfigError, ErrorCode};
use crate::schema::CigenConfig;
use std::path::Path;

pub(super) fn check(config: &CigenConfig, project_dir: &Path) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for entry in &job.inputs {
            let patterns = match entry.strip_prefix('@') {
                Some(group) => config.input_group_patterns(group).unwrap_or_default(),
                None => vec![entry.clone()],
            };
            for pattern in patterns.iter().filter(|pattern| pattern.contains('\\')) {
                if let Err(error) = crate::pathspec::list_files(project_dir, pattern) {
                    errors.push(
                        ConfigError::new(ErrorCode::InvalidInput, format!("{error:#}")).at(&[
                            "workflows",
                            workflow,
                            "jobs",
                            id,
                            "inputs",
                        ]),
                    );
                }
            }
        }
    }
    errors
}
