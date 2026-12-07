//! Job input globs that would match the wrong files, refused when the config loads, with the
//! project at hand, so a job can't skip whatever changed:
//!
//! - A glob with a `\` that matches no files: `src\*.rs` or `docs\[guide]` is almost always a
//!   Windows path, and as glob escapes they match nothing (`pathspec::check_matched`).
//! - A glob that matches no files, but matches some in another case: Windows and macOS open
//!   `README.MD` when git has `README.md`, so the build reads a file the job doesn't hash
//!   (`pathspec::CaseCheck`, #301).
//!
//! Files that differ only in case, where an input matches one, get a warning at generate time.
use super::{ConfigError, ErrorCode};
use crate::pathspec::CaseCheck;
use crate::schema::CigenConfig;
use std::collections::BTreeSet;
use std::path::Path;

/// The warning's code, stable for `--format json`.
pub const CASE_COLLISION: &str = "inputs_differ_only_in_case";

/// Each job input pattern, groups expanded, with the job's id and workflow.
fn patterns(config: &CigenConfig) -> Vec<(&str, &str, String)> {
    let mut found = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for entry in &job.inputs {
            let patterns = match entry.strip_prefix('@') {
                Some(group) => config.input_group_patterns(group).unwrap_or_default(),
                None => vec![entry.clone()],
            };
            found.extend(
                patterns
                    .into_iter()
                    .map(|pattern| (id.as_str(), workflow, pattern)),
            );
        }
    }
    found
}

pub(super) fn check(config: &CigenConfig, project_dir: &Path) -> Vec<ConfigError> {
    let patterns = patterns(config);
    // Listed once, and only when some job has inputs. A project that can't be listed is
    // reported when its inputs are hashed.
    let case = if patterns.is_empty() {
        None
    } else {
        CaseCheck::new(project_dir).ok()
    };
    let mut errors = Vec::new();
    for (id, workflow, pattern) in &patterns {
        let result = if pattern.contains('\\') {
            crate::pathspec::list_files(project_dir, pattern).map(drop)
        } else {
            case.as_ref().map_or(Ok(()), |case| case.check(pattern))
        };
        if let Err(error) = result {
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
    errors
}

/// Warns about each set of files that differ only in case where a job's input matches one: a
/// Windows or macOS checkout keeps only one of them, so a job there builds a different file
/// than the one git hashed on Linux.
pub fn warn_case_collisions(config: &CigenConfig, project_dir: &Path) {
    let patterns: BTreeSet<String> = patterns(config)
        .into_iter()
        .map(|(_, _, pattern)| pattern)
        .collect();
    if patterns.is_empty() {
        return;
    }
    let Ok(case) = CaseCheck::new(project_dir) else {
        return;
    };
    for files in case.collisions(patterns.iter().map(String::as_str)) {
        let named = files
            .iter()
            .map(|file| format!("`{file}`"))
            .collect::<Vec<_>>()
            .join(" and ");
        let message = format!(
            "{named} differ only in case, and a job's inputs match them: a Windows or macOS checkout keeps only one, so a job there may build a different file than the one hashed; rename one"
        );
        crate::report::warn(
            CASE_COLLISION,
            message.clone(),
            format!("warning: {message}"),
        );
    }
}
