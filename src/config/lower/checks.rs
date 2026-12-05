//! Checks across the jobs of a config: the cigen install, input groups, `unclaimed` and the
//! pass store.

use crate::config::code::ErrorCode;
use crate::config::error::ConfigError;
use crate::config::layout::Document;
use crate::config::suggest;
use crate::schema::{CigenConfig, CigenInstall};
use std::collections::BTreeSet;

/// The job `cigen_install` names must exist (a job that failed to parse has its own error).
pub(super) fn check_cigen_install(
    config: &CigenConfig,
    broken: &BTreeSet<String>,
) -> Option<ConfigError> {
    let CigenInstall::Job(job) = &config.cigen_install else {
        return None;
    };
    if config.jobs.contains_key(job) || broken.contains(job) {
        return None;
    }
    Some(
        ConfigError::new(ErrorCode::UnknownJob, format!(
            "`cigen_install` names job `{job}`, which isn't defined"
        ))
        .at(&["cigen_install", "job"])
        .suggest(
            "Name the job that builds cigen and uploads it as the `cigen-bin` artifact, or use `cigen_install: release`.",
        ),
    )
}

pub(super) fn check_input_groups(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for name in config.input_groups.keys() {
        if let Err(error) = config.input_group_patterns(name) {
            errors.push(
                ConfigError::new(ErrorCode::InvalidInput, error.to_string())
                    .at(&["input_groups", name]),
            );
        }
    }
    for (name, patterns) in &config.input_groups {
        for pattern in patterns {
            if let Err(error) = crate::pathspec::check_separators(pattern) {
                errors.push(
                    ConfigError::new(ErrorCode::InvalidInput, error.to_string())
                        .at(&["input_groups", name]),
                );
            }
        }
    }
    let groups: Vec<&str> = config.input_groups.keys().map(String::as_str).collect();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for pattern in job.inputs.iter().filter(|entry| !entry.starts_with('@')) {
            if let Err(error) = crate::pathspec::check_separators(pattern) {
                errors.push(
                    ConfigError::new(ErrorCode::InvalidInput, error.to_string()).at(&[
                        "workflows",
                        workflow,
                        "jobs",
                        id,
                        "inputs",
                    ]),
                );
            }
        }
        for group in job
            .inputs
            .iter()
            .filter_map(|entry| entry.strip_prefix('@'))
        {
            if config.input_groups.contains_key(group) {
                continue;
            }
            let error = ConfigError::new(
                ErrorCode::UnknownInputGroup,
                format!("job `{id}` uses `@{group}`, which isn't defined"),
            )
            .at(&["workflows", workflow, "jobs", id, "inputs"]);
            errors.push(match suggest::closest(group, &groups) {
                Some(close) => error.suggest(format!("did you mean `@{close}`?")),
                None => error.suggest(format!("Define `{group}` under `input_groups`.")),
            });
        }
    }
    errors
}

/// A pass store needs a URL that may carry the run's token, and a workflow that uses it.
pub(super) fn check_pass_store(config: &CigenConfig, document: &Document) -> Vec<ConfigError> {
    let Some(store) = &config.pass_store else {
        return Vec::new();
    };
    let mut errors = Vec::new();
    if !crate::store::may_carry_token(&store.url) {
        errors.push(
            document
                .error_at(
                    ErrorCode::InsecurePassStore,
                    &["pass_store", "url"],
                    format!(
                        "`{}` can't carry the run's token: use an HTTPS URL with no user info",
                        store.url
                    ),
                )
                .suggest("Give the store's `https://` base URL: jobs send it their OIDC token."),
        );
    }
    let planned = config
        .workflows
        .values()
        .any(|workflow| workflow.skip_mode() == crate::schema::SkipMode::Planner);
    if !planned || !config.providers.iter().any(|provider| provider == "github") {
        errors.push(
            document
                .error_at(ErrorCode::UnusedPassStore, &["pass_store"], "no workflow uses the pass store")
                .suggest("Only GitHub Actions workflows with `skip: planner` use `pass_store`: set `skip: planner` on a workflow, or remove `pass_store`."),
        );
    }
    errors
}

/// Each `unclaimed` entry must be a glob, matched like an input (`crate::pathspec`).
pub(super) fn check_unclaimed(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for pattern in &config.unclaimed {
        let error = if pattern.trim().is_empty() {
            ConfigError::new(ErrorCode::InvalidInput, "an `unclaimed` entry is empty")
                .suggest("Give a glob of tracked files, such as `docs/` or `*.md`, or remove it.")
        } else if let Some(group) = pattern.strip_prefix('@') {
            ConfigError::new(
                ErrorCode::InvalidInput,
                format!("`unclaimed` takes globs, not input groups (`{pattern}`)"),
            )
            .suggest(format!(
                "List the files `{group}` shouldn't claim as globs, such as `docs/`."
            ))
        } else if let Err(error) = crate::pathspec::check_separators(pattern) {
            ConfigError::new(ErrorCode::InvalidInput, error.to_string())
        } else {
            continue;
        };
        errors.push(error.at(&["unclaimed"]));
    }
    errors
}
