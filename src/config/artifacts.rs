//! A job's `artifacts:` names the outputs its dependents use. A pass and its outputs are kept
//! in one store entry (DIRECTION.md, "Restoring a skipped producer's outputs"), so the outputs
//! expire with the pass: `retention` can't change that. A `pass_store` keeps passes apart from
//! the outputs, and nothing checks yet that each pass expires no later than its outputs. A
//! matrix job's instances would share the outputs' paths, which isn't built yet. Outputs are
//! unpacked into the checkout of each job that needs them, so each is a path inside it, and
//! `cigen-outputs-<job>`, the run artifact that carries them, is no step's own upload.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        if job.artifacts.is_empty() {
            continue;
        }
        let workflow = job.workflow.as_deref().unwrap_or_default();
        let at = ["workflows", workflow, "jobs", id, "artifacts"];
        for (index, artifact) in job.artifacts.iter().enumerate() {
            let index = index.to_string();
            if let Some(problem) = outside_checkout(&artifact.path) {
                let mut path = at.to_vec();
                path.extend([index.as_str(), "path"]);
                errors.push(
                    ConfigError::new(
                        ErrorCode::InvalidArtifacts,
                        format!(
                            "job `{id}`'s artifact `{}` {problem}, but outputs are unpacked into the checkout of each job that needs it",
                            artifact.path
                        ),
                    )
                    .at(&path)
                    .suggest("Give a plain path relative to the checkout's root, inside it, with no glob (`dist`, `target/release/app`)."),
                );
            }
            if artifact.retention.is_none() {
                continue;
            }
            let mut path = at.to_vec();
            path.extend([index.as_str(), "retention"]);
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidArtifacts,
                    format!(
                        "job `{id}` gives `{}` a `retention`, but its outputs are kept with its pass and expire with it",
                        artifact.path
                    ),
                )
                .at(&path)
                .suggest("Remove `retention`: an output lasts as long as the job's pass."),
            );
        }
        if config.pass_store.is_some() {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidArtifacts,
                    format!(
                        "job `{id}` has `artifacts:`, but `pass_store` keeps its passes apart from them, and cigen can't yet check a pass expires no later than its outputs"
                    ),
                )
                .at(&at)
                .suggest(format!(
                    "Remove `pass_store` to keep each pass in the provider's cache with its outputs, or remove `artifacts:` from `{id}`."
                )),
            );
        }
        let strategy = job
            .github
            .as_ref()
            .is_some_and(|block| block.contains_key("strategy"));
        if job.matrix.is_some() || strategy {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidArtifacts,
                    format!("job `{id}` is a matrix job, and cigen can't restore a matrix job's `artifacts:` yet"),
                )
                .at(&at)
                .suggest(format!(
                    "Remove `artifacts:` from `{id}`: the jobs that need it then run it whenever they run."
                )),
            );
        }
    }
    errors.extend(reserved_uploads(config));
    errors
}

/// Why `path` isn't a plain path inside the checkout: empty, under the home directory, absolute,
/// a glob, git pathspec magic, with a `.`, `..` or empty part, or in `.git`. Outputs are unpacked over each
/// dependent's checkout, so one that could name the checkout's root or `.git` would let a skipped
/// producer's old files replace the new commit's.
fn outside_checkout(path: &str) -> Option<&'static str> {
    let trimmed = path.strip_suffix('/').unwrap_or(path);
    let parts: Vec<&str> = trimmed.split(['/', '\\']).collect();
    if path.trim().is_empty() {
        Some("is empty")
    } else if path.starts_with('~') {
        Some("is under the home directory")
    } else if path.starts_with('/') || path.starts_with('\\') || path.get(1..2) == Some(":") {
        Some("is absolute")
    } else if path.contains(['*', '?', '[', ']', '{', '}', '!']) {
        Some("is a glob")
    } else if path.starts_with(':') {
        Some("starts with `:`, which git reads as pathspec magic")
    } else if parts.contains(&"..") {
        Some("has a `..` part")
    } else if parts.iter().any(|part| *part == "." || part.is_empty()) {
        Some("has a `.` or empty part")
    } else if parts.iter().any(|part| part.eq_ignore_ascii_case(".git")) {
        Some("is in `.git`")
    } else {
        None
    }
}

/// A step's own upload named like an artifact cigen uploads: the one a producer hands its
/// outputs on in (`cigen-outputs-<job>`), or the passes a merge group's gate hands the default
/// branch (`cigen-passes-<attempt>`). The two would clash, and a run can upload a name once.
const RESERVED: [(&str, &str); 2] = [
    (
        "cigen-outputs-",
        "the outputs a job with `artifacts:` hands on",
    ),
    (
        "cigen-passes-",
        "the passes a merge group's gate hands the default branch",
    ),
];

fn reserved_uploads(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for (list, steps) in super::when_skipped::step_lists(job) {
            for (index, step) in steps.iter().enumerate() {
                let crate::schema::Step::Uses(uses) = step else {
                    continue;
                };
                let name = uses.with.get("name").and_then(|name| name.as_str());
                let Some((name, (prefix, what))) = name.and_then(|name| {
                    RESERVED
                        .iter()
                        .find(|(prefix, _)| name.starts_with(prefix))
                        .map(|reserved| (name, *reserved))
                }) else {
                    continue;
                };
                // GitHub reads an action's owner and name in any case.
                if !uses
                    .uses
                    .to_lowercase()
                    .starts_with("actions/upload-artifact@")
                {
                    continue;
                }
                let index = index.to_string();
                let mut at = vec!["workflows", workflow, "jobs", id];
                at.extend(list);
                at.extend([index.as_str(), "with", "name"]);
                errors.push(
                ConfigError::new(
                    ErrorCode::InvalidArtifacts,
                    format!(
                        "job `{id}` uploads an artifact named `{name}`, a name cigen reserves for {what}"
                    ),
                )
                .at(&at)
                .suggest(format!("Name the artifact something that doesn't start with `{prefix}`.")),
            );
            }
        }
    }
    errors
}
