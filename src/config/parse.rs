//! Deserializing one part of the config (the top level, a command, a workflow's settings, a job)
//! and reporting every unknown key in it, not only the first.

use super::code::ErrorCode;
use super::error::ConfigError;
use super::layout::Document;
use super::suggest;
use serde::de::DeserializeOwned;
use serde_yaml::Value;

/// Deserializes the value at `at`, turning unknown-key errors into advice. Any error fails it,
/// with every unknown key reported (see `parse_all`).
pub fn parse<T: DeserializeOwned>(
    value: Value,
    document: &Document,
    at: &[&str],
) -> Result<T, Vec<ConfigError>> {
    match parse_all(value, document, at) {
        (Some(parsed), errors) if errors.is_empty() => Ok(parsed),
        (_, errors) => Err(errors),
    }
}

/// Deserializes the value at `at`, and returns what parsed with every error found.
///
/// serde stops at the first unknown key (`deny_unknown_fields`), so an unknown key directly in
/// this mapping is taken out and the rest parsed again, until it parses or fails for another
/// reason. Each unknown key gets its own error, in the order the document has them, and the value
/// without them is returned when it parses. An unknown key deeper down, or any other error, ends
/// the loop with nothing parsed: it's reported as it is.
pub fn parse_all<T: DeserializeOwned>(
    mut value: Value,
    document: &Document,
    at: &[&str],
) -> (Option<T>, Vec<ConfigError>) {
    let mut errors = Vec::new();
    loop {
        let error = match serde_yaml::from_value(value.clone()) {
            Ok(parsed) => return (Some(parsed), errors),
            Err(error) => error,
        };
        let explained = suggest::explain(&error.to_string());
        let mut path = at.to_vec();
        path.extend(explained.key.as_deref());
        let code = if explained.key.is_some() {
            ErrorCode::UnknownKey
        } else {
            ErrorCode::InvalidValue
        };
        let report = document.error_at(code, &path, explained.message);
        errors.push(match explained.suggestion {
            Some(suggestion) => report.suggest(suggestion),
            None => report,
        });
        // `shift_remove` keeps the other keys in order, so the next error is the next key.
        let removed = match (&mut value, &explained.key) {
            (Value::Mapping(mapping), Some(key)) => mapping.shift_remove(key.as_str()).is_some(),
            _ => false,
        };
        if !removed {
            return (None, errors);
        }
    }
}
