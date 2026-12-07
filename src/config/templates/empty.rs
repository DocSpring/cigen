//! An entry left empty in a map cigen passes on (`github: { if: }`, `checkout: { fetch-depth: }`)
//! is refused, as an empty `env` entry is: passed on, it would become `null` (or fail to
//! generate), and after `extends` it would silently replace a template's value with nothing.
//! So is a setting a template shares one value of (`skip:`, `image:`) left empty in a template
//! or in a job that extends one: it would clear what the templates give the job.

use super::SCALAR_KEYS;
use crate::config::code::ErrorCode;
use crate::config::error::ConfigError;
use crate::config::layout::Document;
use serde_yaml::{Mapping, Value};

/// The maps whose entries cigen passes on as written.
const PASSED_ON: &[&str] = &["github", "circleci", "checkout"];

/// Where the job or template being checked stands with templates.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Templated {
    /// A job without `extends`
    No,
    /// A job with `extends`
    Extends,
    /// A template
    Template,
}

/// An error, with `code`, for each empty entry in `job`'s (or a template's) passed-on maps, and
/// for each empty setting a template shares when `templated` isn't `No`.
pub(super) fn check(
    job: &Mapping,
    document: &Document,
    at: &[&str],
    code: ErrorCode,
    templated: Templated,
) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let clearing = match templated {
        Templated::No => "",
        Templated::Extends => {
            " A job can't clear a setting its templates give it: set the value it should have, or move the setting out of the template, into the jobs that want it."
        }
        Templated::Template => {
            " A template can't clear a setting an earlier template gives: remove it, or set the value its jobs should have."
        }
    };
    for key in PASSED_ON {
        let Some(Value::Mapping(entries)) = job.get(*key) else {
            continue;
        };
        for (entry, value) in entries {
            let (Some(entry), true) = (entry.as_str(), value.is_null()) else {
                continue;
            };
            let mut path = at.to_vec();
            path.extend([*key, entry]);
            errors.push(
                document
                    .error_at(code, &path, format!("`{key}.{entry}` is empty"))
                    .suggest(format!(
                        "Give it a value (`''` for empty text), or remove it to leave it unset.{clearing}"
                    )),
            );
        }
    }
    if templated == Templated::No {
        return errors;
    }
    for key in SCALAR_KEYS {
        if !job.get(*key).is_some_and(Value::is_null) {
            continue;
        }
        let mut path = at.to_vec();
        path.push(key);
        errors.push(
            document
                .error_at(code, &path, format!("`{key}` is empty"))
                .suggest(format!(
                    "Give it a value, or remove it to take the templates' one.{clearing}"
                )),
        );
    }
    errors
}
