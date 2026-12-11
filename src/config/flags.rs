//! Checks commit flags (`flags:`) and the jobs that wait for them (`run_if_flag`). A job left
//! out because its flag isn't set can't leave a job that runs waiting for it, so a job that
//! needs a flag-gated job must wait for the same flags (or fewer of them). `after` only orders
//! jobs, so it may name a flag-gated job freely.

use super::code::ErrorCode;
use super::error::ConfigError;
use super::layout::Document;
use crate::schema::{CigenConfig, FlagConfig};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// Parses the top-level `flags:` mapping one flag at a time, so each problem is an
/// `invalid_flag` error at that flag's path and one bad flag doesn't hide the others.
pub fn parse(
    value: Option<Value>,
    document: &Document,
    errors: &mut Vec<ConfigError>,
) -> BTreeMap<String, FlagConfig> {
    let mut flags = BTreeMap::new();
    let mapping = match value {
        None | Some(Value::Null) => return flags,
        Some(Value::Mapping(mapping)) => mapping,
        Some(_) => {
            errors.push(document.error_at(
                ErrorCode::InvalidFlag,
                &["flags"],
                "`flags` must map each flag's name to its settings",
            ));
            return flags;
        }
    };
    for (name, value) in mapping {
        let Some(name) = name.as_str().map(str::to_string) else {
            errors.push(document.error_at(
                ErrorCode::InvalidFlag,
                &["flags"],
                "a flag's name must be a string",
            ));
            continue;
        };
        match super::parse::parse::<FlagConfig>(value, document, &["flags", &name]) {
            Ok(flag) => {
                flags.insert(name, flag);
            }
            Err(found) => errors.extend(found.into_iter().map(|mut error| {
                error.code = ErrorCode::InvalidFlag;
                error
            })),
        }
    }
    flags
}

/// Whether `name` can name a flag: a lowercase letter, then lowercase letters, digits or `_`.
fn valid_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (name, flag) in &config.flags {
        if !valid_name(name) {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidFlag,
                    format!("`{name}` can't name a flag"),
                )
                .at(&["flags", name])
                .suggest("Name it with lowercase letters, digits and `_`, starting with a letter (`run_all`)."),
            );
        }
        let no_subject = flag.subject.is_empty() && flag.parameter.is_some();
        if !no_subject && (flag.subject.trim().is_empty() || flag.subject.contains(['\n', '\r'])) {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidFlag,
                    format!("flag `{name}` needs a `subject` of one line to look for, or a `parameter`"),
                )
                .at(&["flags", name, "subject"])
                .suggest(
                    "Give the text a commit's subject contains to set it, such as `[run all]`, or a pipeline parameter that sets it (`parameter: weekly`).",
                ),
            );
        }
    }
    errors.extend(super::flag_parameters::check(config));

    let mut by_subject: BTreeMap<&str, &str> = BTreeMap::new();
    for (name, flag) in config
        .flags
        .iter()
        .filter(|(_, flag)| !flag.subject.is_empty())
    {
        if let Some(first) = by_subject.insert(flag.subject.as_str(), name) {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidFlag,
                    format!("flags `{first}` and `{name}` have the same `subject`, so one commit always sets both"),
                )
                .at(&["flags", name, "subject"])
                .suggest("Give each flag its own text, or keep one flag and list it in both jobs' `run_if_flag`."),
            );
        }
    }

    let gated = config.jobs.values().any(|job| !job.run_if_flag.is_empty());
    if (gated || !config.flags.is_empty()) && config.providers.iter().any(|p| p == "github") {
        errors.push(
            ConfigError::new(
                ErrorCode::InvalidFlag,
                "GitHub Actions doesn't read commit flags yet, only CircleCI does",
            )
            .at(&["flags"])
            .suggest("Remove `flags` and every `run_if_flag` for GitHub Actions."),
        );
    }

    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for flag in &job.run_if_flag {
            if !config.flags.contains_key(flag) {
                let names: Vec<&str> = config.flags.keys().map(String::as_str).collect();
                errors.push(
                    ConfigError::new(
                        ErrorCode::InvalidFlag,
                        format!("job `{id}` waits for flag `{flag}`, which `flags` doesn't define"),
                    )
                    .at(&["workflows", workflow, "jobs", id, "run_if_flag"])
                    .suggest(if names.is_empty() {
                        format!("Define it under the top-level `flags:` (`{flag}: {{ subject: '[...]' }}`).")
                    } else {
                        format!("Flags: {}.", names.join(", "))
                    }),
                );
            }
        }
    }

    errors.extend(built_by_errors(config));

    // A config whose graph can't be built is reported where it's built.
    let Ok(needs) = crate::orchestrator::generated_needs(config) else {
        return errors;
    };
    for (id, needed) in &needs {
        let Some(job) = config.jobs.get(id) else {
            continue;
        };
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for need in needed {
            let Some(upstream) = config.jobs.get(need) else {
                continue;
            };
            if upstream.run_if_flag.is_empty() {
                continue;
            }
            let covered = !job.run_if_flag.is_empty()
                && job
                    .run_if_flag
                    .iter()
                    .all(|flag| upstream.run_if_flag.contains(flag));
            if !covered {
                let flags = upstream.run_if_flag.join(", ");
                errors.push(
                    ConfigError::new(
                        ErrorCode::InvalidFlag,
                        format!(
                            "job `{id}` needs `{need}`, which runs only with flag {flags}, but `{id}` can run without it"
                        ),
                    )
                    .at(&["workflows", workflow, "jobs", id, "needs"])
                    .suggest(format!(
                        "Give `{id}` a `run_if_flag` with only flags `{need}` waits for ({flags}), or put `{need}` in its `after` if it uses nothing `{need}` makes."
                    )),
                );
            }
        }
    }
    errors
}

/// A job that runs in an image a flag-gated job builds (`image: { built_by }`) must wait for the
/// same flags. The build job is only in its `after`, which may name a gated job, but the job pulls
/// the tag the build would push: with the build left out after a change, nothing pushes it.
fn built_by_errors(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let Some(build_id) = job.image_built_by.as_deref() else {
            continue;
        };
        let Some(build) = config.jobs.get(build_id) else {
            continue;
        };
        if build.run_if_flag.is_empty()
            || (!job.run_if_flag.is_empty()
                && job
                    .run_if_flag
                    .iter()
                    .all(|flag| build.run_if_flag.contains(flag)))
        {
            continue;
        }
        let flags = build.run_if_flag.join(", ");
        let workflow = job.workflow.as_deref().unwrap_or_default();
        errors.push(
            ConfigError::new(
                ErrorCode::InvalidFlag,
                format!(
                    "job `{id}` runs in the image `{build_id}` builds, which runs only with flag {flags}, but `{id}` can run without it"
                ),
            )
            .at(&["workflows", workflow, "jobs", id, "image"])
            .suggest(format!(
                "Give `{id}` a `run_if_flag` with only flags `{build_id}` waits for ({flags}), or take `run_if_flag` off `{build_id}`: after a change, nothing would push the tag `{id}` pulls."
            )),
        );
    }
    errors
}

/// `run_if_flag: []` on the job at `at` (its path, ending with its id), which would read as
/// no `run_if_flag` at all: an error, since the job's author meant it to wait for something.
pub fn empty_list(job: &Value, document: &Document, at: &[&str]) -> Option<ConfigError> {
    let list = job.as_mapping()?.get("run_if_flag")?.as_sequence()?;
    if !list.is_empty() {
        return None;
    }
    let mut key = at.to_vec();
    key.push("run_if_flag");
    let id = at.last().copied().unwrap_or_default();
    Some(
        document
            .error_at(
                ErrorCode::InvalidFlag,
                &key,
                format!("job `{id}` has `run_if_flag: []`, which names no flag"),
            )
            .suggest(
                "Name the flags it waits for, or remove `run_if_flag` to run it on every commit.",
            ),
    )
}

/// The code of [`warnings`].
pub const WARNING_CODE: &str = "flag_subject_overlap";

/// A flag whose `subject` contains another's: every commit that sets it sets the other too.
pub fn warnings(config: &CigenConfig) -> Vec<String> {
    let mut warnings = Vec::new();
    for (name, flag) in &config.flags {
        for (other, inner) in &config.flags {
            if name != other
                && !inner.subject.is_empty()
                && flag.subject != inner.subject
                && flag.subject.contains(inner.subject.as_str())
            {
                warnings.push(format!(
                    "flag `{name}`'s subject `{}` contains flag `{other}`'s (`{}`), so a commit that sets `{name}` sets `{other}` too",
                    flag.subject, inner.subject
                ));
            }
        }
    }
    warnings
}
