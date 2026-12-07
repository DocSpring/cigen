//! Checks commit flags (`flags:`) and the jobs that wait for them (`run_if_flag`). A job left
//! out because its flag isn't set can't leave a job that runs waiting for it, so a job that
//! needs a flag-gated job must wait for the same flags (or fewer of them). `after` only orders
//! jobs, so it may name a flag-gated job freely.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;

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
        if flag.subject.trim().is_empty() || flag.subject.contains(['\n', '\r']) {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidFlag,
                    format!("flag `{name}` needs a `subject` of one line to look for"),
                )
                .at(&["flags", name, "subject"])
                .suggest(
                    "Give the text a commit's subject contains to set it, such as `[run all]`.",
                ),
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
