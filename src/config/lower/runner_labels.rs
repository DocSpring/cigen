//! `github: { runner_labels }` (#1107): the loader takes it out of the `github:` block, whose
//! other keys pass into the generated workflow untouched (GitHub would refuse a workflow with
//! `runner_labels` in it), and checks each mapping (`schema::mapping_error`).

use super::ConfigError;
use crate::config::code::ErrorCode;
use crate::config::layout::Document;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

const KEY: &str = "runner_labels";

/// `github` without `runner_labels`, and the mapping it held, by label.
pub(super) fn take(
    github: Option<Mapping>,
    document: &Document,
    errors: &mut Vec<ConfigError>,
) -> (Option<Mapping>, BTreeMap<String, String>) {
    let Some(mut github) = github else {
        return (None, BTreeMap::new());
    };
    let mut labels = BTreeMap::new();
    let Some(value) = github.remove(KEY) else {
        return (Some(github), labels);
    };
    let Value::Mapping(map) = value else {
        errors.push(
            document
                .error_at(
                    ErrorCode::NotAMapping,
                    &["github", KEY],
                    "`github.runner_labels` must map runner labels to platforms",
                )
                .suggest("Write it as `runner_labels: { macos-latest: macos-arm64 }`."),
        );
        return (Some(github), labels);
    };
    for (label, platform) in map {
        let (Value::String(label), Value::String(platform)) = (&label, &platform) else {
            errors.push(
                document
                    .error_at(
                        ErrorCode::InvalidValue,
                        &["github", KEY],
                        "each `github.runner_labels` entry must be a label and a platform, both text",
                    )
                    .suggest("Write it as `macos-latest: macos-arm64`."),
            );
            continue;
        };
        if let Some((message, suggestion)) = crate::schema::mapping_error(label, platform) {
            errors.push(
                document
                    .error_at(ErrorCode::InvalidValue, &["github", KEY, label], message)
                    .suggest(suggestion),
            );
            continue;
        }
        labels.insert(label.clone(), platform.clone());
    }
    (Some(github), labels)
}
