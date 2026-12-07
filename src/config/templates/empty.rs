//! An entry left empty in a map cigen passes on (`github: { if: }`, `checkout: { fetch-depth: }`)
//! is refused, as an empty `env` entry is: passed on, it would become `null` (or fail to
//! generate), and after `extends` it would silently replace a template's value with nothing.

use crate::config::code::ErrorCode;
use crate::config::error::ConfigError;
use crate::config::layout::Document;
use serde_yaml::{Mapping, Value};

/// The maps whose entries cigen passes on as written.
const PASSED_ON: &[&str] = &["github", "circleci", "checkout"];

/// An error, with `code`, for each empty entry in `job`'s (or a template's) passed-on maps.
pub(super) fn check(
    job: &Mapping,
    document: &Document,
    at: &[&str],
    code: ErrorCode,
) -> Vec<ConfigError> {
    let mut errors = Vec::new();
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
                    .suggest(
                        "Give it a value, or remove it. A job can't clear a setting its templates give it: move the setting out of the template, into the jobs that want it.",
                    ),
            );
        }
    }
    errors
}
