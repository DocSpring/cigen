//! Checks variant flags: flags with `values`, which jobs read as `${{ flags.<name> }}`. A
//! variant has exactly two values and a `default` among them, and the commit picks the other by
//! setting the flag. Its values become a CircleCI pipeline parameter's `enum`, so each is a plain
//! word. A variant only picks a value: it doesn't run every job (`effect`), gate a job
//! (`run_if_flag`), or let a fork's pull request pick (`forks`), since a variant can pick what a
//! job builds or deploys.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, FlagConfig};

/// Whether `value` can be a variant's value: a letter or digit, then letters, digits, `.`, `_`
/// or `-`, so it's the same text in YAML, a shell word, JSON and a CircleCI `enum`.
fn valid_value(value: &str) -> bool {
    value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn error(name: &str, key: &str, message: String, fix: &str) -> ConfigError {
    ConfigError::new(ErrorCode::InvalidFlag, message)
        .at(&["flags", name, key])
        .suggest(fix)
}

fn check_flag(name: &str, flag: &FlagConfig, errors: &mut Vec<ConfigError>) {
    if flag.values.is_empty() {
        if flag.default.is_some() {
            errors.push(error(
                name,
                "default",
                format!("flag `{name}` has a `default` but no `values`"),
                "Give it two `values` (`values: [home, cloud]`), or remove `default`.",
            ));
        }
        return;
    }
    let distinct: std::collections::BTreeSet<&String> = flag.values.iter().collect();
    if flag.values.len() != 2 || distinct.len() != 2 {
        errors.push(error(
            name,
            "values",
            format!("flag `{name}` needs exactly two different `values`"),
            "A variant picks between two values (`values: [home, cloud]`): the `default`, and the other when the commit sets the flag.",
        ));
    }
    for value in &flag.values {
        if !valid_value(value) {
            errors.push(error(
                name,
                "values",
                format!("flag `{name}` has the value `{value}`, which isn't a plain word"),
                "Use letters, digits, `.`, `_` and `-`, starting with a letter or digit.",
            ));
        }
    }
    match &flag.default {
        Some(default) if flag.values.contains(default) => {}
        Some(default) => errors.push(error(
            name,
            "default",
            format!("flag `{name}` has the `default` `{default}`, which isn't one of its `values`"),
            "Make `default` one of the two `values`.",
        )),
        None => errors.push(error(
            name,
            "values",
            format!("flag `{name}` has `values` but no `default`"),
            "Say which value a commit that doesn't set the flag gets (`default: home`).",
        )),
    }
    if flag.effect.is_some() {
        errors.push(error(
            name,
            "effect",
            format!("flag `{name}` has `values` and an `effect`"),
            "A variant only picks a value: use a separate flag for `effect: rerun`.",
        ));
    }
    if flag.forks {
        errors.push(error(
            name,
            "forks",
            format!("flag `{name}` has `values`, so a fork's pull request can't set it"),
            "Remove `forks: true`: a fork's pull request always gets the variant's `default`.",
        ));
    }
}

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (name, flag) in &config.flags {
        check_flag(name, flag, &mut errors);
    }
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for name in &job.run_if_flag {
            if config
                .flags
                .get(name)
                .is_some_and(|flag| !flag.values.is_empty())
            {
                errors.push(
                    ConfigError::new(
                        ErrorCode::InvalidFlag,
                        format!("job `{id}` waits for flag `{name}`, which picks a value rather than switching jobs on"),
                    )
                    .at(&["workflows", workflow, "jobs", id, "run_if_flag"])
                    .suggest(format!(
                        "Read the value in the job as `${{{{ flags.{name} }}}}`, or wait for a flag without `values`."
                    )),
                );
            }
        }
    }
    errors
}
